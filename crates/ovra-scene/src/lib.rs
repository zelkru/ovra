//! The Ovra scene model.
//!
//! A scene is the complete, serializable state of the console: engine
//! settings, strips, buses, routing, and processing. Scenes are stored as
//! TOML so they are readable, diffable, and portable between Windows and Linux.

#![forbid(unsafe_code)]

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
        }
    }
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
        }
    }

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
        }
        for b in &self.buses {
            if !(FADER_MIN_DB..=FADER_MAX_DB).contains(&b.gain_db) {
                return invalid(format!(
                    "bus \"{}\" gain {} dB is out of range",
                    b.id, b.gain_db
                ));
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
}
