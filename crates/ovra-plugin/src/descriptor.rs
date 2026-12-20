//! Format-neutral description of a plugin class found on disk.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Plugin binary format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginFormat {
    /// CLAP (`.clap`).
    Clap,
    /// VST3 (`.vst3` bundle or single file).
    Vst3,
}

impl PluginFormat {
    /// File extension used by this format, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Clap => "clap",
            Self::Vst3 => "vst3",
        }
    }

    /// Guess the format from a path extension.
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "clap" => Some(Self::Clap),
            "vst3" => Some(Self::Vst3),
            _ => None,
        }
    }
}

/// One instantiable plugin class. A single file or bundle may expose several.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginDescriptor {
    /// Binary format.
    pub format: PluginFormat,
    /// Stable identifier: the CLAP plugin id, or the VST3 class id as 32 upper-case hex digits.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Vendor name, empty when unknown.
    pub vendor: String,
    /// Version string, empty when unknown.
    pub version: String,
    /// File or bundle that contains the class.
    pub path: PathBuf,
    /// Format specific categories (VST3 sub categories, CLAP features).
    pub categories: Vec<String>,
    /// True for audio effects (the only kind an insert slot can host).
    pub is_effect: bool,
    /// True for instruments (synths, samplers).
    pub is_instrument: bool,
}

impl PluginDescriptor {
    /// Key suitable for per-class lookups: `format:id`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.format.extension(), self.id)
    }
}

/// Classify a VST3 class from its category and sub categories.
///
/// Returns `(is_effect, is_instrument)`. Only `Audio Module Class` entries are
/// plugins; controller and other classes yield `(false, false)`.
pub(crate) fn classify_vst3(category: &str, subcategories: &[String]) -> (bool, bool) {
    if category != "Audio Module Class" {
        return (false, false);
    }
    let has = |s: &str| subcategories.iter().any(|c| c.eq_ignore_ascii_case(s));
    let instrument = has("Instrument");
    // Anything that is not an instrument is treated as an effect (Fx, Analyzer, etc.).
    (!instrument, instrument)
}

/// Classify a CLAP plugin from its feature list.
pub(crate) fn classify_clap(features: &[String]) -> (bool, bool) {
    let has = |s: &str| features.iter().any(|c| c == s);
    (has("audio-effect"), has("instrument"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vst3_classification() {
        let fx = vec!["Fx".to_string(), "Reverb".to_string()];
        assert_eq!(classify_vst3("Audio Module Class", &fx), (true, false));
        let inst = vec!["Instrument".to_string(), "Synth".to_string()];
        assert_eq!(classify_vst3("Audio Module Class", &inst), (false, true));
        assert_eq!(
            classify_vst3("Component Controller Class", &fx),
            (false, false)
        );
    }

    #[test]
    fn clap_classification() {
        let f = vec!["audio-effect".to_string(), "reverb".to_string()];
        assert_eq!(classify_clap(&f), (true, false));
    }

    #[test]
    fn format_from_path() {
        assert_eq!(
            PluginFormat::from_path("a/B.VST3".as_ref()),
            Some(PluginFormat::Vst3)
        );
        assert_eq!(
            PluginFormat::from_path("a/b.clap".as_ref()),
            Some(PluginFormat::Clap)
        );
        assert_eq!(PluginFormat::from_path("a/b.dll".as_ref()), None);
    }
}
