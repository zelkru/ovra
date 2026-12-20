//! The session: authoritative owner of the scene while Ovra runs.
//!
//! Every client edits the console through a [`Session`]. The session
//! validates each edit, updates the scene model, forwards a real-time
//! command to the engine, records undo history, and autosaves. Edits that
//! change structure (devices, strips, buses) rebuild the engine.

use std::mem::Discriminant;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ovra_control::{recall, BusIndex, Command, Event, StripIndex};
use ovra_scene::{EqBandConfig, Scene, SceneError, FADER_MAX_DB, FADER_MIN_DB};

use ovra_graph::PluginRequest;

use crate::plugins::PluginHost;
use crate::{EngineError, EngineHandle, StartOptions};

/// Delay between the last edit and the automatic save.
const AUTOSAVE_DELAY: Duration = Duration::from_millis(1000);
/// Edits of the same control within this window merge into one undo step,
/// so a fader drag is undone in one step.
const COALESCE_WINDOW: Duration = Duration::from_millis(600);
/// Maximum undo depth.
const UNDO_DEPTH: usize = 256;
/// Bands per equalizer, mirrored from the DSP layer.
const EQ_BANDS: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum SessionError {
    #[error(transparent)]
    Scene(#[from] SceneError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error("no strip at index {0}")]
    NoStrip(u16),
    #[error("no bus at index {0}")]
    NoBus(u16),
    #[error("EQ band {0} does not exist")]
    NoBand(u8),
    #[error("bus \"{0}\" is a privacy bus; open it explicitly")]
    PrivacyLocked(String),
    #[error("no snapshot named \"{0}\"")]
    NoSnapshot(String),
    #[error("the scene has no file path; save it with save_as")]
    NoPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EditKey {
    kind: Discriminant<Command>,
    target: u32,
    band: u8,
}

fn edit_key(cmd: &Command) -> EditKey {
    use Command::*;
    let (target, band) = match *cmd {
        SetStripGain { strip, .. }
        | SetStripPan { strip, .. }
        | SetStripMute { strip, .. }
        | SetStripSolo { strip, .. }
        | SetStripMono { strip, .. }
        | SetStripGate { strip, .. }
        | SetStripCompressor { strip, .. }
        | SetStripEqEnabled { strip, .. } => (strip.0 as u32, 0),
        SetStripEqBand { strip, band, .. } => (strip.0 as u32, band),
        SetRoute { strip, bus, .. } => ((strip.0 as u32) << 16 | bus.0 as u32, 0),
        SetBusGain { bus, .. }
        | SetBusMute { bus, .. }
        | SetBusMono { bus, .. }
        | SetBusEqEnabled { bus, .. } => (bus.0 as u32, 0),
        SetBusEqBand { bus, band, .. } => (bus.0 as u32, band),
    };
    EditKey {
        kind: std::mem::discriminant(cmd),
        target,
        band,
    }
}

/// True when two scenes differ only in mix parameters, so one can be
/// reached from the other with commands instead of an engine rebuild.
fn same_structure(a: &Scene, b: &Scene) -> bool {
    a.engine == b.engine
        && a.strips.len() == b.strips.len()
        && a.buses.len() == b.buses.len()
        && a.strips.iter().zip(&b.strips).all(|(x, y)| {
            x.id == y.id
                && x.kind == y.kind
                && x.device == y.device
                && x.input == y.input
                && x.inserts == y.inserts
        })
        && a.buses.iter().zip(&b.buses).all(|(x, y)| {
            x.id == y.id && x.kind == y.kind && x.device == y.device && x.inserts == y.inserts
        })
}

/// True when two scenes use the same strips, buses, and devices, so the
/// graph can be replaced without reopening device streams.
fn same_devices(a: &Scene, b: &Scene) -> bool {
    a.engine == b.engine
        && a.strips.len() == b.strips.len()
        && a.buses.len() == b.buses.len()
        && a.strips.iter().zip(&b.strips).all(|(x, y)| {
            x.id == y.id && x.kind == y.kind && x.device == y.device && x.input == y.input
        })
        && a.buses
            .iter()
            .zip(&b.buses)
            .all(|(x, y)| x.id == y.id && x.device == y.device)
}

/// The authoritative console state and its connection to the engine.
pub struct Session {
    scene: Scene,
    plugins: PluginHost,
    path: Option<PathBuf>,
    engine: Option<EngineHandle>,
    dirty_since: Option<Instant>,
    undo: Vec<Scene>,
    redo: Vec<Scene>,
    last_edit: Option<(EditKey, Instant)>,
    pending_events: Vec<Event>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("path", &self.path)
            .field("running", &self.engine.is_some())
            .field("dirty", &self.dirty_since.is_some())
            .finish_non_exhaustive()
    }
}

impl Session {
    /// Creates a session. Privacy buses are closed, whatever the file says.
    pub fn new(mut scene: Scene, path: Option<PathBuf>) -> Self {
        for bus in scene.buses.iter_mut().filter(|b| b.privacy) {
            bus.mute = true;
        }
        Self {
            scene,
            plugins: PluginHost::new(),
            path,
            engine: None,
            dirty_since: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            pending_events: Vec::new(),
        }
    }

    /// Opens a scene file.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SessionError> {
        let path = path.as_ref();
        Ok(Self::new(Scene::load(path)?, Some(path.to_owned())))
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty_since.is_some()
    }

    pub fn engine(&self) -> Option<&EngineHandle> {
        self.engine.as_ref()
    }

    pub fn is_running(&self) -> bool {
        self.engine.is_some()
    }

    /// The running plugin in a strip or bus insert slot, for parameters,
    /// state, and editor windows. `None` when the slot holds a built-in
    /// processor, the plugin failed to load, or the engine is stopped.
    pub fn plugin_mut(
        &mut self,
        owner: ovra_graph::SlotOwner,
        slot: usize,
    ) -> Option<&mut ovra_plugin::PluginControl> {
        self.plugins.control_mut(owner, slot)
    }

    /// Visits every running plugin (for example to service editor windows).
    pub fn for_each_plugin(&mut self, f: impl FnMut(&mut ovra_plugin::PluginControl)) {
        self.plugins.for_each_control(f);
    }

    /// Number of hosted plugin instances running.
    pub fn live_plugins(&self) -> usize {
        self.plugins.live()
    }

    /// Starts (or restarts) the engine for the current scene.
    pub fn start(&mut self) -> Result<(), SessionError> {
        self.capture_plugin_states();
        self.shutdown_engine();
        let host = &mut self.plugins;
        let mut factory = |req: &PluginRequest<'_>| host.instantiate(req);
        self.engine = Some(crate::start_with(
            &self.scene,
            StartOptions {
                // Privacy buses were closed when the scene was loaded; any
                // that are open now were opened deliberately.
                keep_open_privacy_buses: true,
                plugins: Some(&mut factory),
            },
        )?);
        Ok(())
    }

    pub fn stop(&mut self) {
        self.capture_plugin_states();
        if self.engine.is_some() {
            self.shutdown_engine();
            self.pending_events.push(Event::Stopped);
        }
    }

    /// Stops the engine and shuts down every hosted plugin cleanly.
    fn shutdown_engine(&mut self) {
        if let Some(engine) = self.engine.take() {
            let host = &mut self.plugins;
            engine.shutdown(&self.scene, &mut |p| host.release(p));
        }
    }

    /// Stores the state of every running plugin in the current scene, so it
    /// survives saves, rebuilds, and undo.
    fn capture_plugin_states(&mut self) {
        if self.plugins.live() > 0 {
            self.plugins.capture_states(&mut self.scene);
        }
    }

    /// Returns plugin processors from graphs the audio thread has retired.
    fn collect_retired(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            let host = &mut self.plugins;
            engine.collect_garbage(&mut |p| host.release(p));
        }
    }

    /// Brings a running engine to a structurally changed scene: replaces the
    /// graph in place when devices are unchanged, otherwise restarts.
    fn rebuild(&mut self, previous: &Scene) -> Result<(), SessionError> {
        if self.engine.is_none() {
            return Ok(());
        }
        if same_devices(previous, &self.scene) {
            self.collect_retired();
            let host = &mut self.plugins;
            let mut factory = |req: &PluginRequest<'_>| host.instantiate(req);
            let engine = self.engine.as_mut().expect("checked above");
            if engine.replace_graph(&self.scene, Some(&mut factory)) {
                return Ok(());
            }
        }
        self.start()
    }

    fn send(&mut self, cmd: Command) {
        if let Some(engine) = self.engine.as_mut() {
            engine.send(cmd);
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
    }

    fn push_undo(&mut self, key: Option<EditKey>) {
        let now = Instant::now();
        let coalesce = match (key, self.last_edit) {
            (Some(k), Some((last, at))) => k == last && now.duration_since(at) < COALESCE_WINDOW,
            _ => false,
        };
        if !coalesce {
            self.undo.push(self.scene.clone());
            if self.undo.len() > UNDO_DEPTH {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = key.map(|k| (k, now));
    }

    /// Applies a mix edit. Opening a privacy bus through this method is
    /// refused; use [`Session::open_privacy_bus`].
    pub fn apply(&mut self, cmd: Command) -> Result<(), SessionError> {
        if let Command::SetBusMute { bus, mute: false } = cmd {
            let b = self
                .scene
                .buses
                .get(bus.0 as usize)
                .ok_or(SessionError::NoBus(bus.0))?;
            if b.privacy && b.mute {
                return Err(SessionError::PrivacyLocked(b.id.clone()));
            }
        }
        let before = self.scene.clone();
        let key = edit_key(&cmd);
        if let Err(e) = self.mutate(&cmd) {
            self.scene = before;
            return Err(e);
        }
        // Record the pre-edit state for undo.
        let after = std::mem::replace(&mut self.scene, before);
        self.push_undo(Some(key));
        self.scene = after;
        self.send(cmd);
        self.mark_dirty();
        if let Command::SetBusMute { bus, mute: true } = cmd {
            if self.privacy_node(bus) {
                // Remove the virtual node so applications lose the device.
                return self.restart_if_running();
            }
        }
        Ok(())
    }

    /// True when `bus` is a privacy bus served as an Ovra virtual node, which
    /// exists only while the bus is open.
    fn privacy_node(&self, bus: BusIndex) -> bool {
        cfg!(target_os = "linux")
            && self.scene.buses.get(bus.0 as usize).is_some_and(|b| {
                b.privacy && b.kind == ovra_scene::BusKind::Virtual && b.device.is_none()
            })
    }

    fn restart_if_running(&mut self) -> Result<(), SessionError> {
        if self.engine.is_some() {
            self.start()?;
        }
        Ok(())
    }

    /// Applies an edit addressed by stable ids, for remote clients.
    pub fn strip_index(&self, id: &str) -> Option<StripIndex> {
        self.scene.strip_index(id).map(|i| StripIndex(i as u16))
    }

    pub fn bus_index(&self, id: &str) -> Option<BusIndex> {
        self.scene.bus_index(id).map(|i| BusIndex(i as u16))
    }

    /// Opens a privacy bus. This is the only way to unmute one.
    pub fn open_privacy_bus(&mut self, bus: BusIndex) -> Result<(), SessionError> {
        let b = self
            .scene
            .buses
            .get(bus.0 as usize)
            .ok_or(SessionError::NoBus(bus.0))?;
        if !b.mute {
            return Ok(());
        }
        self.push_undo(None);
        self.scene.buses[bus.0 as usize].mute = false;
        self.send(Command::SetBusMute { bus, mute: false });
        self.pending_events.push(Event::PrivacyBusOpened { bus });
        self.mark_dirty();
        if self.privacy_node(bus) {
            // Create the virtual node now that the bus is open.
            return self.restart_if_running();
        }
        Ok(())
    }

    fn mutate(&mut self, cmd: &Command) -> Result<(), SessionError> {
        let clamp_db = |db: f32| db.clamp(FADER_MIN_DB, FADER_MAX_DB);
        let scene = &mut self.scene;
        let bus_ids: Vec<String> = scene.buses.iter().map(|b| b.id.clone()).collect();
        macro_rules! strip {
            ($i:expr) => {
                scene
                    .strips
                    .get_mut($i.0 as usize)
                    .ok_or(SessionError::NoStrip($i.0))?
            };
        }
        macro_rules! bus {
            ($i:expr) => {
                scene
                    .buses
                    .get_mut($i.0 as usize)
                    .ok_or(SessionError::NoBus($i.0))?
            };
        }
        fn set_band(
            bands: &mut Vec<EqBandConfig>,
            band: u8,
            config: EqBandConfig,
        ) -> Result<(), SessionError> {
            let i = band as usize;
            if i >= EQ_BANDS {
                return Err(SessionError::NoBand(band));
            }
            if bands.len() <= i {
                bands.resize(i + 1, EqBandConfig::default());
            }
            bands[i] = config;
            Ok(())
        }
        match *cmd {
            Command::SetStripGain { strip, db } => strip!(strip).gain_db = clamp_db(db),
            Command::SetStripPan { strip, pan } => strip!(strip).pan = pan.clamp(-1.0, 1.0),
            Command::SetStripMute { strip, mute } => strip!(strip).mute = mute,
            Command::SetStripSolo { strip, solo } => strip!(strip).solo = solo,
            Command::SetStripMono { strip, mono } => strip!(strip).mono = mono,
            Command::SetRoute {
                strip,
                bus,
                enabled,
            } => {
                let id = bus_ids
                    .get(bus.0 as usize)
                    .ok_or(SessionError::NoBus(bus.0))?
                    .clone();
                let s = strip!(strip);
                s.routes.retain(|r| *r != id);
                if enabled {
                    s.routes.push(id);
                    // Keep routes in bus order for stable, diffable files.
                    s.routes
                        .sort_by_key(|r| bus_ids.iter().position(|b| b == r).unwrap_or(usize::MAX));
                }
            }
            Command::SetStripGate { strip, gate } => strip!(strip).gate = gate,
            Command::SetStripCompressor { strip, compressor } => {
                strip!(strip).compressor = compressor
            }
            Command::SetStripEqEnabled { strip, enabled } => strip!(strip).eq.enabled = enabled,
            Command::SetStripEqBand {
                strip,
                band,
                config,
            } => set_band(&mut strip!(strip).eq.bands, band, config)?,
            Command::SetBusGain { bus, db } => bus!(bus).gain_db = clamp_db(db),
            Command::SetBusMute { bus, mute } => bus!(bus).mute = mute,
            Command::SetBusMono { bus, mono } => bus!(bus).mono = mono,
            Command::SetBusEqEnabled { bus, enabled } => bus!(bus).eq.enabled = enabled,
            Command::SetBusEqBand { bus, band, config } => {
                set_band(&mut bus!(bus).eq.bands, band, config)?
            }
        }
        Ok(())
    }

    /// Changes structure (devices, strips, buses, engine settings). The
    /// edited scene is validated first; on success the engine is rebuilt if
    /// it is running.
    pub fn edit_structure(&mut self, edit: impl FnOnce(&mut Scene)) -> Result<(), SessionError> {
        self.capture_plugin_states();
        let mut next = self.scene.clone();
        edit(&mut next);
        next.validate()?;
        // A bus that just became a privacy bus closes immediately.
        for (i, bus) in next.buses.iter_mut().enumerate() {
            let was_private = self
                .scene
                .buses
                .iter()
                .find(|b| b.id == bus.id)
                .is_some_and(|b| b.privacy);
            if bus.privacy && !was_private {
                bus.mute = true;
                let _ = i;
            }
        }
        self.push_undo(None);
        let previous = std::mem::replace(&mut self.scene, next);
        self.mark_dirty();
        self.rebuild(&previous)
    }

    /// Brings the engine to the current scene after an undo, redo, or
    /// snapshot recall.
    fn sync_engine(&mut self, previous: &Scene) -> Result<(), SessionError> {
        if self.engine.is_none() {
            return Ok(());
        }
        if !same_structure(previous, &self.scene) {
            return self.rebuild(previous);
        }
        let mut commands = recall::commands_for_scene(&self.scene);
        // Recall closes privacy buses by policy; reopen those the scene
        // explicitly holds open (reached by undo or redo of a deliberate open).
        for (i, bus) in self.scene.buses.iter().enumerate() {
            if bus.privacy && !bus.mute {
                commands.push(Command::SetBusMute {
                    bus: BusIndex(i as u16),
                    mute: false,
                });
            }
        }
        for cmd in commands {
            self.send(cmd);
        }
        Ok(())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Reverts the last edit. Returns `false` when there is nothing to undo.
    pub fn undo(&mut self) -> Result<bool, SessionError> {
        let Some(prev) = self.undo.pop() else {
            return Ok(false);
        };
        self.capture_plugin_states();
        let current = std::mem::replace(&mut self.scene, prev);
        self.sync_engine(&current)?;
        self.redo.push(current);
        self.last_edit = None;
        self.mark_dirty();
        Ok(true)
    }

    /// Re-applies the last undone edit.
    pub fn redo(&mut self) -> Result<bool, SessionError> {
        let Some(next) = self.redo.pop() else {
            return Ok(false);
        };
        self.capture_plugin_states();
        let current = std::mem::replace(&mut self.scene, next);
        self.sync_engine(&current)?;
        self.undo.push(current);
        self.last_edit = None;
        self.mark_dirty();
        Ok(true)
    }

    /// Stores the current mix as a named snapshot, replacing one with the
    /// same name.
    pub fn capture_snapshot(&mut self, name: &str) {
        self.push_undo(None);
        let snap = self.scene.capture_snapshot(name);
        self.scene.snapshots.retain(|s| s.name != name);
        self.scene.snapshots.push(snap);
        self.mark_dirty();
    }

    /// Recalls a named snapshot. Privacy buses stay closed.
    pub fn recall_snapshot(&mut self, name: &str) -> Result<(), SessionError> {
        let snap = self
            .scene
            .snapshots
            .iter()
            .find(|s| s.name == name)
            .cloned()
            .ok_or_else(|| SessionError::NoSnapshot(name.to_owned()))?;
        self.push_undo(None);
        self.scene.apply_snapshot(&snap);
        for cmd in recall::commands_for_snapshot(&self.scene) {
            self.send(cmd);
        }
        self.mark_dirty();
        Ok(())
    }

    /// Saves to the session's path.
    pub fn save(&mut self) -> Result<(), SessionError> {
        let path = self.path.clone().ok_or(SessionError::NoPath)?;
        self.capture_plugin_states();
        self.scene.save(&path)?;
        self.dirty_since = None;
        Ok(())
    }

    /// Saves to a new path and adopts it.
    pub fn save_as(&mut self, path: impl Into<PathBuf>) -> Result<(), SessionError> {
        self.path = Some(path.into());
        self.save()
    }

    /// Housekeeping; call regularly (for example once per UI frame).
    /// Autosaves after a quiet period and returns pending events.
    pub fn tick(&mut self) -> Vec<Event> {
        self.collect_retired();
        for reason in self.plugins.take_errors() {
            self.pending_events.push(Event::Rejected { reason });
        }
        if let (Some(since), Some(_)) = (self.dirty_since, &self.path) {
            if since.elapsed() >= AUTOSAVE_DELAY {
                if let Err(e) = self.save() {
                    self.pending_events.push(Event::Rejected {
                        reason: format!("autosave failed: {e}"),
                    });
                    self.dirty_since = None;
                }
            }
        }
        let mut events = std::mem::take(&mut self.pending_events);
        if let Some(engine) = &self.engine {
            events.extend(engine.poll_events());
        }
        events
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown_engine();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session::new(Scene::default_console(), None)
    }

    #[test]
    fn privacy_bus_is_closed_on_open_and_refuses_plain_unmute() {
        let mut scene = Scene::default_console();
        let b2 = scene.bus_index("B2").unwrap();
        scene.buses[b2].mute = false;
        let mut s = Session::new(scene, None);
        assert!(s.scene().buses[b2].mute);
        let r = s.apply(Command::SetBusMute {
            bus: BusIndex(b2 as u16),
            mute: false,
        });
        assert!(matches!(r, Err(SessionError::PrivacyLocked(_))));
        s.open_privacy_bus(BusIndex(b2 as u16)).unwrap();
        assert!(!s.scene().buses[b2].mute);
        assert!(s
            .tick()
            .iter()
            .any(|e| matches!(e, Event::PrivacyBusOpened { .. })));
    }

    #[test]
    fn edits_update_the_scene_and_undo_restores_it() {
        let mut s = session();
        let a2 = s.bus_index("A2").unwrap();
        s.apply(Command::SetStripGain {
            strip: StripIndex(0),
            db: -6.0,
        })
        .unwrap();
        s.apply(Command::SetRoute {
            strip: StripIndex(0),
            bus: a2,
            enabled: true,
        })
        .unwrap();
        assert_eq!(s.scene().strips[0].gain_db, -6.0);
        assert_eq!(s.scene().strips[0].routes, vec!["A2", "B1"]);
        assert!(s.undo().unwrap());
        assert_eq!(s.scene().strips[0].routes, vec!["B1"]);
        assert!(s.undo().unwrap());
        assert_eq!(s.scene().strips[0].gain_db, 0.0);
        assert!(!s.undo().unwrap());
        assert!(s.redo().unwrap());
        assert_eq!(s.scene().strips[0].gain_db, -6.0);
    }

    #[test]
    fn fader_drag_coalesces_into_one_undo_step() {
        let mut s = session();
        for db in [-1.0, -2.0, -3.0, -4.0] {
            s.apply(Command::SetStripGain {
                strip: StripIndex(1),
                db,
            })
            .unwrap();
        }
        assert!(s.undo().unwrap());
        assert_eq!(s.scene().strips[1].gain_db, 0.0);
        assert!(!s.can_undo());
    }

    #[test]
    fn rejects_bad_indices_without_side_effects() {
        let mut s = session();
        let before = s.scene().clone();
        assert!(s
            .apply(Command::SetStripMute {
                strip: StripIndex(99),
                mute: true
            })
            .is_err());
        assert!(s
            .apply(Command::SetStripEqBand {
                strip: StripIndex(0),
                band: 8,
                config: EqBandConfig::default()
            })
            .is_err());
        assert_eq!(s.scene(), &before);
        assert!(!s.can_undo());
    }

    #[test]
    fn structural_edit_validates_and_closes_new_privacy_bus() {
        let mut s = session();
        assert!(s
            .edit_structure(|sc| sc.strips[0].routes.push("Z9".into()))
            .is_err());
        s.edit_structure(|sc| {
            let a2 = sc.bus_index("A2").unwrap();
            sc.buses[a2].privacy = true;
        })
        .unwrap();
        let a2 = s.scene().bus_index("A2").unwrap();
        assert!(s.scene().buses[a2].mute);
    }

    #[test]
    fn snapshots_capture_and_recall_mix() {
        let mut s = session();
        s.capture_snapshot("Class");
        s.apply(Command::SetStripMute {
            strip: StripIndex(0),
            mute: true,
        })
        .unwrap();
        s.recall_snapshot("Class").unwrap();
        assert!(!s.scene().strips[0].mute);
        assert!(s.recall_snapshot("Nope").is_err());
    }

    #[test]
    fn autosaves_after_quiet_period() {
        let dir = std::env::temp_dir().join(format!("ovra-session-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scene.toml");
        let mut s = Session::new(Scene::default_console(), Some(path.clone()));
        s.apply(Command::SetBusGain {
            bus: BusIndex(0),
            db: -3.0,
        })
        .unwrap();
        s.dirty_since = Some(Instant::now() - AUTOSAVE_DELAY);
        s.tick();
        assert!(!s.is_dirty());
        assert_eq!(Scene::load(&path).unwrap().buses[0].gain_db, -3.0);
        std::fs::remove_dir_all(dir).ok();
    }
}
