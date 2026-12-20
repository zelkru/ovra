//! Interface settings kept next to the scene in the per-user config folder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub width: f32,
    pub height: f32,
    pub zoom: f32,
    pub mini: bool,
    /// Mixer and Advanced are opt-in views. Older files default to Voice.
    pub mixer: bool,
    pub advanced: bool,
    /// Last voice preset applied per strip id (for display only).
    pub presets: std::collections::BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            width: 560.0,
            height: 380.0,
            zoom: 1.0,
            mini: false,
            mixer: false,
            advanced: false,
            presets: Default::default(),
        }
    }
}

/// The per-user Ovra config directory.
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ovra")
}

pub fn scene_path() -> PathBuf {
    config_dir().join("scene.toml")
}

fn settings_path() -> PathBuf {
    config_dir().join("ui.toml")
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Self = std::fs::read_to_string(settings_path())
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default();
        // The original full console opened at 1360 x 820.
        if !s.advanced && !s.mixer && (s.width, s.height) == (1360.0, 820.0) {
            (s.width, s.height) = (560.0, 380.0);
        }
        s.width = s.width.clamp(480.0, 7680.0);
        s.height = s.height.clamp(300.0, 4320.0);
        s.zoom = ovra_ui::theme::clamp_zoom(s.zoom);
        s
    }

    pub fn save(&self) {
        let _ = std::fs::create_dir_all(config_dir());
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = std::fs::write(settings_path(), text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_through_toml() {
        let s = Settings {
            width: 1200.0,
            height: 700.0,
            zoom: 1.25,
            mini: true,
            mixer: false,
            advanced: true,
            presets: Default::default(),
        };
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.width, 1200.0);
        assert!(back.mini);
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = toml::from_str("zoom = 1.5").unwrap();
        assert_eq!(s.zoom, 1.5);
        assert_eq!(s.width, Settings::default().width);
        assert!(!s.mixer);
        assert!(!s.advanced);
    }
}
