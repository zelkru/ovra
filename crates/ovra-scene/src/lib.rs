//! The Ovra scene model.
//!
//! A scene is the complete, serializable state of the console: engine
//! settings, strips, buses, routing, and processing. Scenes are stored as
//! TOML so they are readable, diffable, and portable between Windows and Linux.

#![forbid(unsafe_code)]

pub mod import;
pub mod presets;

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Current scene file format version.
pub const SCENE_VERSION: u32 = 1;

/// Upper bound on buses, set by the routing bitmask width in the engine.
pub const MAX_BUSES: usize = 32;

/// Upper bound on strips.
pub const MAX_STRIPS: usize = 64;

/// Fader range, in dB.
pub const FADER_MIN_DB: f32 = -60.0;
pub const FADER_MAX_DB: f32 = 12.0;

/// Upper bound on insert slots per strip or bus.
pub const MAX_INSERTS: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum SceneError {
    #[error("failed to read scene file: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to parse scene: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("failed to serialize scene: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("unsupported scene version {found}; this build reads version {SCENE_VERSION}")]
    Version { found: u32 },
    #[error("invalid scene: {0}")]
    Invalid(String),
}

/// Latency profile. Selects buffer sizes and backend modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LatencyProfile {
    /// Maximum robustness for weak hardware or heavy plugin chains.
    Safe,
    /// Shared-mode devices with small periods. The default.
    #[default]
    Balanced,
    /// Exclusive or ASIO devices, smallest stable buffers.
    Performance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineConfig {
    pub sample_rate: u32,
    /// Requested device buffer in frames. `0` lets the profile decide.
    pub buffer_frames: u32,
    pub profile: LatencyProfile,
    /// The bus whose output device drives the engine clock.
    pub clock_bus: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            buffer_frames: 0,
            profile: LatencyProfile::Balanced,
            clock_bus: Some("A1".into()),
        }
    }
}

/// A reference to an audio device, resolved by name at runtime so scenes
/// survive device re-enumeration and move between machines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceRef {
    pub name: String,
    /// Backend hint such as `wasapi`, `asio`, or `pipewire`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
}

impl DeviceRef {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            backend: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StripKind {
    /// Reads a physical capture device.
    Hardware,
    /// Reads a virtual playback device that applications output into.
    Virtual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BusKind {
    /// "A" bus: delivered to a physical playback device.
    Physical,
    /// "B" bus: exposed to the system as a virtual capture device.
    Virtual,
}

/// Which device channels feed a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "layout", content = "channels")]
pub enum InputChannels {
    Mono(u16),
    Stereo(u16, u16),
}

impl Default for InputChannels {
    fn default() -> Self {
        Self::Stereo(0, 1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilterShape {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
    BandPass,
    Notch,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EqBandConfig {
    pub enabled: bool,
    pub shape: FilterShape,
    pub freq: f32,
    pub q: f32,
    pub gain_db: f32,
}

impl Default for EqBandConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            shape: FilterShape::Peak,
            freq: 1_000.0,
            q: 0.707,
            gain_db: 0.0,
        }
    }
}

impl EqBandConfig {
    pub const fn new(shape: FilterShape, freq: f32, q: f32, gain_db: f32) -> Self {
        Self {
            enabled: true,
            shape,
            freq,
            q,
            gain_db,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EqConfig {
    pub enabled: bool,
    pub bands: Vec<EqBandConfig>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GateConfig {
    pub enabled: bool,
    pub threshold_db: f32,
    pub range_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
}

impl Default for GateConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -50.0,
            range_db: -80.0,
            attack_ms: 0.5,
            hold_ms: 50.0,
            release_ms: 120.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompressorConfig {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub knee_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
}

impl Default for CompressorConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_db: -18.0,
            ratio: 3.0,
            knee_db: 6.0,
            attack_ms: 5.0,
            release_ms: 80.0,
            makeup_db: 0.0,
        }
    }
}

/// Plugin format of a hosted insert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PluginFormat {
    Clap,
    Vst3,
}

fn default_mix() -> f32 {
    1.0
}

fn default_deesser_freq() -> f32 {
    6_500.0
}

fn default_deesser_threshold() -> f32 {
    -28.0
}

fn default_deesser_reduction() -> f32 {
    8.0
}

fn default_limiter_ceiling() -> f32 {
    -1.0
}

fn default_limiter_release() -> f32 {
    60.0
}

/// What an insert slot runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum InsertProcessor {
    /// A hosted third-party plugin (milestone M4).
    Plugin {
        format: PluginFormat,
        /// CLAP plugin id, or VST3 class UID in hex.
        id: String,
        name: String,
        /// Path of the plugin binary or bundle.
        path: String,
        /// Opaque plugin state, base64 encoded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
    /// Built-in de-esser.
    DeEsser {
        #[serde(default = "default_deesser_freq")]
        freq: f32,
        #[serde(default = "default_deesser_threshold")]
        threshold_db: f32,
        /// Largest attenuation applied to sibilance, in dB.
        #[serde(default = "default_deesser_reduction")]
        max_reduction_db: f32,
        /// Attenuate the whole signal instead of only the sibilance band.
        #[serde(default)]
        wideband: bool,
    },
    /// Built-in brickwall limiter.
    Limiter {
        #[serde(default = "default_limiter_ceiling")]
        ceiling_db: f32,
        #[serde(default = "default_limiter_release")]
        release_ms: f32,
    },
}

/// One slot in a strip or bus insert chain. Slots run in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertSlot {
    /// A bypassed slot passes audio through untouched.
    #[serde(default)]
    pub bypass: bool,
    /// Dry/wet mix, 0 (dry) to 1 (wet).
    #[serde(default = "default_mix")]
    pub mix: f32,
    pub processor: InsertProcessor,
}

impl InsertSlot {
    pub fn new(processor: InsertProcessor) -> Self {
        Self {
            bypass: false,
            mix: 1.0,
            processor,
        }
    }
}

fn validate_inserts(owner: &str, inserts: &[InsertSlot]) -> Result<(), SceneError> {
    let invalid = |m: String| Err(SceneError::Invalid(m));
    if inserts.len() > MAX_INSERTS {
        return invalid(format!(
            "{owner} has {} inserts, the limit is {MAX_INSERTS}",
            inserts.len()
        ));
    }
    for (i, slot) in inserts.iter().enumerate() {
        if !(0.0..=1.0).contains(&slot.mix) {
            return invalid(format!(
                "{owner} insert {i} mix {} is out of range",
                slot.mix
            ));
        }
        if let InsertProcessor::Plugin { id, path, .. } = &slot.processor {
            if id.is_empty() || path.is_empty() {
                return invalid(format!("{owner} insert {i} plugin needs an id and a path"));
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StripConfig {
    pub id: String,
    pub name: String,
    pub kind: StripKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceRef>,
    #[serde(default)]
    pub input: InputChannels,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub mono: bool,
    /// Bus ids this strip sends to.
    #[serde(default)]
    pub routes: Vec<String>,
    #[serde(default)]
    pub gate: GateConfig,
    #[serde(default)]
    pub eq: EqConfig,
    #[serde(default)]
    pub compressor: CompressorConfig,
    /// Insert chain, run after the built-in processing. At most [`MAX_INSERTS`].
    #[serde(default)]
    pub inserts: Vec<InsertSlot>,
}

impl StripConfig {
    pub fn new(id: &str, name: &str, kind: StripKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            device: None,
            input: InputChannels::default(),
            gain_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            mono: false,
            routes: Vec::new(),
            gate: GateConfig::default(),
            eq: EqConfig::default(),
            compressor: CompressorConfig::default(),
            inserts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusConfig {
    pub id: String,
    pub name: String,
    pub kind: BusKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceRef>,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub mono: bool,
    /// A privacy bus starts muted on every launch and is shown with a
    /// persistent indicator. Opening it is always an explicit user action.
    #[serde(default)]
    pub privacy: bool,
    #[serde(default)]
    pub eq: EqConfig,
    /// Insert chain, run after the EQ. At most [`MAX_INSERTS`].
    #[serde(default)]
    pub inserts: Vec<InsertSlot>,
}

impl BusConfig {
    pub fn new(id: &str, name: &str, kind: BusKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            device: None,
            gain_db: 0.0,
            mute: false,
            mono: false,
            privacy: false,
            eq: EqConfig::default(),
            inserts: Vec::new(),
        }
    }
}

/// Mix state of one strip inside a [`Snapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StripMix {
    pub id: String,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub pan: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub mono: bool,
    #[serde(default)]
    pub routes: Vec<String>,
}

/// Mix state of one bus inside a [`Snapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusMix {
    pub id: String,
    #[serde(default)]
    pub gain_db: f32,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub mono: bool,
}

/// A named mix state: faders, pans, mutes, solos, and routing. Processing
/// (EQ, dynamics, inserts) and devices are not part of a snapshot.
///
/// Applying is lenient: ids that no longer exist and routes to missing buses
/// are skipped. Applying never opens a privacy bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub name: String,
    #[serde(default, rename = "strip")]
    pub strips: Vec<StripMix>,
    #[serde(default, rename = "bus")]
    pub buses: Vec<BusMix>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub engine: EngineConfig,
    #[serde(default, rename = "strip")]
    pub strips: Vec<StripConfig>,
    #[serde(default, rename = "bus")]
    pub buses: Vec<BusConfig>,
    /// Named mix states, recalled by name.
    #[serde(default, rename = "snapshot")]
    pub snapshots: Vec<Snapshot>,
}

impl Scene {
    /// The default console: three hardware strips, two virtual strips,
    /// three physical buses, and two virtual buses. B2 is a privacy bus.
    pub fn default_console() -> Self {
        let mut strips = vec![
            StripConfig::new("mic-1", "Microphone", StripKind::Hardware),
            StripConfig::new("mic-2", "Microphone 2", StripKind::Hardware),
            StripConfig::new("line-1", "Line In", StripKind::Hardware),
            StripConfig::new("virtual-1", "System", StripKind::Virtual),
            StripConfig::new("virtual-2", "Communication", StripKind::Virtual),
        ];
        for s in strips.iter_mut().take(3) {
            s.input = InputChannels::Mono(0);
            s.routes = vec!["B1".into()];
        }
        strips[3].routes = vec!["A1".into()];
        strips[4].routes = vec!["A1".into()];

        let mut buses = vec![
            BusConfig::new("A1", "Headphones", BusKind::Physical),
            BusConfig::new("A2", "Speakers", BusKind::Physical),
            BusConfig::new("A3", "Output 3", BusKind::Physical),
            BusConfig::new("B1", "Stream Mic", BusKind::Virtual),
            BusConfig::new("B2", "Class Mic", BusKind::Virtual),
        ];
        buses[4].privacy = true;

        Self {
            version: SCENE_VERSION,
            name: "Default".into(),
            engine: EngineConfig::default(),
            strips,
            buses,
            snapshots: Vec::new(),
        }
    }

    /// Captures the current mix state under `name`.
    pub fn capture_snapshot(&self, name: &str) -> Snapshot {
        Snapshot {
            name: name.into(),
            strips: self
                .strips
                .iter()
                .map(|s| StripMix {
                    id: s.id.clone(),
                    gain_db: s.gain_db,
                    pan: s.pan,
                    mute: s.mute,
                    solo: s.solo,
                    mono: s.mono,
                    routes: s.routes.clone(),
                })
                .collect(),
            buses: self
                .buses
                .iter()
                .map(|b| BusMix {
                    id: b.id.clone(),
                    gain_db: b.gain_db,
                    mute: b.mute,
                    mono: b.mono,
                })
                .collect(),
        }
    }

    /// Applies a snapshot by id. Unknown ids and routes to buses that no
    /// longer exist are skipped, values are clamped to their valid range, and
    /// a privacy bus that is muted stays muted.
    pub fn apply_snapshot(&mut self, snapshot: &Snapshot) {
        let bus_ids: HashSet<String> = self.buses.iter().map(|b| b.id.clone()).collect();
        for mix in &snapshot.strips {
            let Some(strip) = self.strips.iter_mut().find(|s| s.id == mix.id) else {
                continue;
            };
            strip.gain_db = mix.gain_db.clamp(FADER_MIN_DB, FADER_MAX_DB);
            strip.pan = mix.pan.clamp(-1.0, 1.0);
            strip.mute = mix.mute;
            strip.solo = mix.solo;
            strip.mono = mix.mono;
            let mut routes: Vec<String> = Vec::new();
            for r in &mix.routes {
                if bus_ids.contains(r) && !routes.contains(r) {
                    routes.push(r.clone());
                }
            }
            strip.routes = routes;
        }
        for mix in &snapshot.buses {
            let Some(bus) = self.buses.iter_mut().find(|b| b.id == mix.id) else {
                continue;
            };
            bus.gain_db = mix.gain_db.clamp(FADER_MIN_DB, FADER_MAX_DB);
            bus.mono = mix.mono;
            bus.mute = if bus.privacy {
                bus.mute || mix.mute
            } else {
                mix.mute
            };
        }
    }

    /// Parses and validates a scene. Version 1 files written before snapshots
    /// and inserts existed parse unchanged: the new fields default to empty.
    /// Future incompatible versions will be migrated here before validation.
    pub fn from_toml(text: &str) -> Result<Self, SceneError> {
        let scene: Scene = toml::from_str(text)?;
        scene.validate()?;
        Ok(scene)
    }

    pub fn to_toml(&self) -> Result<String, SceneError> {
        Ok(toml::to_string_pretty(self)?)
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        Self::from_toml(&std::fs::read_to_string(path)?)
    }

    /// Writes atomically: the scene goes to a temporary sibling file that is
    /// then renamed over the target, so a crash never leaves a torn file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        self.validate()?;
        let path = path.as_ref();
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, self.to_toml()?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn bus_index(&self, id: &str) -> Option<usize> {
        self.buses.iter().position(|b| b.id == id)
    }

    pub fn strip_index(&self, id: &str) -> Option<usize> {
        self.strips.iter().position(|s| s.id == id)
    }

    pub fn validate(&self) -> Result<(), SceneError> {
        let invalid = |m: String| Err(SceneError::Invalid(m));
        if self.version != SCENE_VERSION {
            return Err(SceneError::Version {
                found: self.version,
            });
        }
        if self.buses.len() > MAX_BUSES {
            return invalid(format!(
                "{} buses exceed the limit of {MAX_BUSES}",
                self.buses.len()
            ));
        }
        if self.strips.len() > MAX_STRIPS {
            return invalid(format!(
                "{} strips exceed the limit of {MAX_STRIPS}",
                self.strips.len()
            ));
        }
        let mut seen = HashSet::new();
        for id in self
            .buses
            .iter()
            .map(|b| &b.id)
            .chain(self.strips.iter().map(|s| &s.id))
        {
            if !seen.insert(id.as_str()) {
                return invalid(format!("duplicate id \"{id}\""));
            }
        }
        for s in &self.strips {
            if !(FADER_MIN_DB..=FADER_MAX_DB).contains(&s.gain_db) {
                return invalid(format!(
                    "strip \"{}\" gain {} dB is out of range",
                    s.id, s.gain_db
                ));
            }
            if !(-1.0..=1.0).contains(&s.pan) {
                return invalid(format!("strip \"{}\" pan {} is out of range", s.id, s.pan));
            }
            for r in &s.routes {
                if self.bus_index(r).is_none() {
                    return invalid(format!("strip \"{}\" routes to unknown bus \"{r}\"", s.id));
                }
            }
            validate_inserts(&format!("strip \"{}\"", s.id), &s.inserts)?;
        }
        for b in &self.buses {
            if !(FADER_MIN_DB..=FADER_MAX_DB).contains(&b.gain_db) {
                return invalid(format!(
                    "bus \"{}\" gain {} dB is out of range",
                    b.id, b.gain_db
                ));
            }
            validate_inserts(&format!("bus \"{}\"", b.id), &b.inserts)?;
        }
        let mut names = HashSet::new();
        for snap in &self.snapshots {
            if snap.name.trim().is_empty() {
                return invalid("snapshot with an empty name".into());
            }
            if !names.insert(snap.name.as_str()) {
                return invalid(format!("duplicate snapshot \"{}\"", snap.name));
            }
            for m in &snap.strips {
                if !(FADER_MIN_DB..=FADER_MAX_DB).contains(&m.gain_db)
                    || !(-1.0..=1.0).contains(&m.pan)
                {
                    return invalid(format!(
                        "snapshot \"{}\" strip \"{}\" has a value out of range",
                        snap.name, m.id
                    ));
                }
            }
            for m in &snap.buses {
                if !(FADER_MIN_DB..=FADER_MAX_DB).contains(&m.gain_db) {
                    return invalid(format!(
                        "snapshot \"{}\" bus \"{}\" gain is out of range",
                        snap.name, m.id
                    ));
                }
            }
        }
        if let Some(clock) = &self.engine.clock_bus {
            if self.bus_index(clock).is_none() {
                return invalid(format!("clock bus \"{clock}\" does not exist"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_console_is_valid_and_round_trips() {
        let scene = Scene::default_console();
        scene.validate().unwrap();
        let text = scene.to_toml().unwrap();
        let back = Scene::from_toml(&text).unwrap();
        assert_eq!(scene, back);
    }

    #[test]
    fn b2_is_a_privacy_bus_by_default() {
        let scene = Scene::default_console();
        let b2 = &scene.buses[scene.bus_index("B2").unwrap()];
        assert!(b2.privacy);
        assert_eq!(b2.kind, BusKind::Virtual);
    }

    #[test]
    fn rejects_unknown_route() {
        let mut scene = Scene::default_console();
        scene.strips[0].routes.push("B9".into());
        assert!(matches!(scene.validate(), Err(SceneError::Invalid(_))));
    }

    #[test]
    fn rejects_duplicate_ids() {
        let mut scene = Scene::default_console();
        scene.strips[1].id = "mic-1".into();
        assert!(scene.validate().is_err());
    }

    #[test]
    fn parses_hand_written_scene() {
        let text = r#"
            version = 1
            name = "Podcast"

            [engine]
            sample_rate = 48000
            profile = "performance"
            clock_bus = "A1"

            [[strip]]
            id = "voice"
            name = "Voice"
            kind = "hardware"
            device = { name = "Shure MV7" }
            input = { layout = "mono", channels = 0 }
            routes = ["A1", "B1"]
            compressor = { enabled = true, ratio = 4.0 }

            [[bus]]
            id = "A1"
            name = "Headphones"
            kind = "physical"

            [[bus]]
            id = "B1"
            name = "Stream Mic"
            kind = "virtual"
            privacy = true
        "#;
        let scene = Scene::from_toml(text).unwrap();
        assert_eq!(scene.engine.profile, LatencyProfile::Performance);
        assert_eq!(scene.strips[0].input, InputChannels::Mono(0));
        assert!(scene.strips[0].compressor.enabled);
        assert_eq!(scene.strips[0].compressor.ratio, 4.0);
        assert!(scene.buses[1].privacy);
    }

    const DOC_EXAMPLE: &str = r#"
        version = 1
        name = "Podcast"

        [engine]
        sample_rate = 48000
        buffer_frames = 0
        profile = "balanced"
        clock_bus = "A1"

        [[strip]]
        id = "voice"
        name = "Voice"
        kind = "hardware"
        device = { name = "Shure MV7" }
        input = { layout = "mono", channels = 0 }
        gain_db = 0.0
        pan = 0.0
        routes = ["A1", "B1"]
        gate = { enabled = true, threshold_db = -48.0 }
        compressor = { enabled = true, threshold_db = -20.0, ratio = 3.0 }

        [strip.eq]
        enabled = true
        bands = [
          { enabled = true, shape = "high-pass", freq = 80.0, q = 0.707 },
          { enabled = true, shape = "peak", freq = 3500.0, q = 1.0, gain_db = 2.5 },
        ]

        [[bus]]
        id = "A1"
        name = "Headphones"
        kind = "physical"
        device = { name = "Headphones" }

        [[bus]]
        id = "B1"
        name = "Stream"
        kind = "virtual"

        [[bus]]
        id = "B2"
        name = "Class Mic"
        kind = "virtual"
        device = { name = "CABLE-B Input" }
        privacy = true
    "#;

    #[test]
    fn version_1_file_without_new_fields_still_parses() {
        let scene = Scene::from_toml(DOC_EXAMPLE).unwrap();
        assert_eq!(scene.version, SCENE_VERSION);
        assert!(scene.snapshots.is_empty());
        assert!(scene.strips[0].inserts.is_empty());
        assert!(scene.buses[0].inserts.is_empty());
        assert_eq!(scene.strips[0].eq.bands.len(), 2);
    }

    #[test]
    fn snapshot_capture_and_apply_round_trip() {
        let mut scene = Scene::default_console();
        let snap = scene.capture_snapshot("Before");
        scene.strips[0].gain_db = -10.0;
        scene.strips[0].mute = true;
        scene.strips[0].routes = vec!["A1".into(), "B2".into()];
        scene.buses[0].gain_db = 3.0;
        scene.apply_snapshot(&snap);
        assert_eq!(scene.capture_snapshot("Before"), snap);
        assert_eq!(scene.strips[0].routes, vec!["B1".to_string()]);
    }

    #[test]
    fn apply_snapshot_skips_unknown_ids_and_routes() {
        let mut scene = Scene::default_console();
        let mut snap = scene.capture_snapshot("S");
        snap.strips.push(StripMix {
            id: "ghost".into(),
            gain_db: 0.0,
            pan: 0.0,
            mute: true,
            solo: false,
            mono: false,
            routes: vec![],
        });
        snap.strips[0].routes = vec!["B1".into(), "B9".into(), "B1".into()];
        snap.strips[0].gain_db = 100.0;
        scene.apply_snapshot(&snap);
        assert_eq!(scene.strips.len(), 5);
        assert_eq!(scene.strips[0].routes, vec!["B1".to_string()]);
        assert_eq!(scene.strips[0].gain_db, FADER_MAX_DB);
        scene.validate().unwrap();
    }

    #[test]
    fn apply_snapshot_never_opens_a_privacy_bus() {
        let mut scene = Scene::default_console();
        let b2 = scene.bus_index("B2").unwrap();
        scene.buses[b2].mute = true;
        let mut snap = scene.capture_snapshot("Open");
        snap.buses[b2].mute = false;
        scene.apply_snapshot(&snap);
        assert!(scene.buses[b2].mute);
        // Closing is allowed, and non-privacy buses follow the snapshot.
        scene.buses[b2].mute = false;
        snap.buses[b2].mute = true;
        snap.buses[0].mute = true;
        scene.apply_snapshot(&snap);
        assert!(scene.buses[b2].mute);
        assert!(scene.buses[0].mute);
    }

    #[test]
    fn snapshots_round_trip_through_toml() {
        let mut scene = Scene::default_console();
        scene.strips[0].gain_db = -4.5;
        let snap = scene.capture_snapshot("Class");
        scene.snapshots.push(snap);
        let text = scene.to_toml().unwrap();
        assert!(text.contains("[[snapshot]]"));
        assert!(text.contains("[[snapshot.strip]]"));
        assert_eq!(Scene::from_toml(&text).unwrap(), scene);
    }

    #[test]
    fn rejects_duplicate_and_empty_snapshot_names() {
        let mut scene = Scene::default_console();
        scene.snapshots.push(scene.capture_snapshot("A"));
        scene.snapshots.push(scene.capture_snapshot("A"));
        assert!(scene.validate().is_err());
        scene.snapshots[1].name = " ".into();
        assert!(scene.validate().is_err());
    }

    #[test]
    fn snapshot_with_stale_ids_and_routes_is_valid() {
        let mut scene = Scene::default_console();
        let mut snap = scene.capture_snapshot("Old");
        snap.strips[0].routes.push("B9".into());
        snap.buses.push(BusMix {
            id: "gone".into(),
            gain_db: 0.0,
            mute: false,
            mono: false,
        });
        scene.snapshots.push(snap);
        scene.validate().unwrap();
    }

    #[test]
    fn rejects_out_of_range_snapshot_values() {
        let mut scene = Scene::default_console();
        let mut snap = scene.capture_snapshot("Bad");
        snap.strips[0].pan = 2.0;
        scene.snapshots.push(snap);
        assert!(scene.validate().is_err());
    }

    #[test]
    fn inserts_parse_with_defaults() {
        let text = r#"
            version = 1
            name = "x"

            [[strip]]
            id = "voice"
            name = "Voice"
            kind = "hardware"
            inserts = [
              { processor = { type = "plugin", format = "clap", id = "org.example.reverb", name = "Reverb", path = "C:/clap/reverb.clap" }, mix = 0.3 },
              { bypass = true, processor = { type = "de-esser" } },
              { processor = { type = "limiter", ceiling_db = -0.5 } },
            ]

            [[bus]]
            id = "A1"
            name = "A"
            kind = "physical"
        "#;
        let scene = Scene::from_toml(text).unwrap();
        let ins = &scene.strips[0].inserts;
        assert_eq!(ins.len(), 3);
        assert_eq!(ins[0].mix, 0.3);
        assert!(matches!(
            &ins[0].processor,
            InsertProcessor::Plugin {
                format: PluginFormat::Clap,
                state: None,
                ..
            }
        ));
        assert!(ins[1].bypass);
        assert_eq!(ins[1].mix, 1.0);
        assert!(matches!(
            ins[1].processor,
            InsertProcessor::DeEsser { max_reduction_db, .. } if max_reduction_db == 8.0
        ));
        assert!(matches!(
            ins[2].processor,
            InsertProcessor::Limiter { ceiling_db, release_ms }
                if ceiling_db == -0.5 && release_ms == 60.0
        ));
        assert_eq!(Scene::from_toml(&scene.to_toml().unwrap()).unwrap(), scene);
    }

    #[test]
    fn inserts_on_buses_round_trip_with_plugin_state() {
        let mut scene = Scene::default_console();
        scene.buses[0]
            .inserts
            .push(InsertSlot::new(InsertProcessor::Plugin {
                format: PluginFormat::Vst3,
                id: "ABCDEF0123456789ABCDEF0123456789".into(),
                name: "Verb".into(),
                path: "C:/vst3/Verb.vst3".into(),
                state: Some("c3RhdGU=".into()),
            }));
        let back = Scene::from_toml(&scene.to_toml().unwrap()).unwrap();
        assert_eq!(back, scene);
    }

    #[test]
    fn rejects_too_many_inserts_bad_mix_and_unknown_fields() {
        let limiter = || {
            InsertSlot::new(InsertProcessor::Limiter {
                ceiling_db: -1.0,
                release_ms: 60.0,
            })
        };
        let mut scene = Scene::default_console();
        scene.strips[0].inserts = (0..MAX_INSERTS).map(|_| limiter()).collect();
        scene.validate().unwrap();
        scene.strips[0].inserts.push(limiter());
        assert!(scene.validate().is_err());
        scene.strips[0].inserts.truncate(1);
        scene.strips[0].inserts[0].mix = 1.5;
        assert!(scene.validate().is_err());
        scene.strips[0].inserts[0].mix = 1.0;
        scene.buses[0].inserts = (0..=MAX_INSERTS).map(|_| limiter()).collect();
        assert!(scene.validate().is_err());

        let typo = r#"
            version = 1
            name = "x"
            [[strip]]
            id = "v"
            name = "V"
            kind = "hardware"
            inserts = [{ processor = { type = "limiter", ceilingdb = 1.0 } }]

            [[bus]]
            id = "A1"
            name = "A"
            kind = "physical"
        "#;
        assert!(Scene::from_toml(&typo.replace("ceilingdb", "ceiling_db")).is_ok());
        assert!(Scene::from_toml(typo).is_err());
    }

    #[test]
    fn rejects_plugin_without_id_or_path() {
        let mut scene = Scene::default_console();
        scene.strips[0]
            .inserts
            .push(InsertSlot::new(InsertProcessor::Plugin {
                format: PluginFormat::Clap,
                id: String::new(),
                name: "x".into(),
                path: "p".into(),
                state: None,
            }));
        assert!(scene.validate().is_err());
    }
}
