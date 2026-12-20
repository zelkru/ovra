//! Voice presets: complete, named strip settings for people who do not want
//! to tune an equalizer.
//!
//! Scene presets set the EQ, gate and compressor. When requested and space
//! permits, a de-esser precedes the plugins. A limiter ends the chain.
//! Desktop controls share the catalog but preserve existing insert settings.

use crate::{
    CompressorConfig, EqBandConfig, EqConfig, FilterShape, GateConfig, InsertProcessor, InsertSlot,
    StripConfig, MAX_INSERTS,
};

/// A preset as shown in a picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoicePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

/// The preset new microphone strips start with.
pub const DEFAULT_VOICE_PRESET: &str = "fifine-am8-podcaster";

/// Every voice preset, in picker order.
pub const VOICE_PRESETS: &[VoicePreset] = &[
    VoicePreset {
        id: DEFAULT_VOICE_PRESET,
        name: "Fifine AM8 podcaster",
        description: "Warm, full low end with a clean, clear top. Broadcast style, not overdone.",
    },
    VoicePreset {
        id: "natural",
        name: "Natural",
        description: "Your voice as it is, just steadier and free of rumble.",
    },
    VoicePreset {
        id: "broadcast",
        name: "Broadcast",
        description: "Radio-style presence and even level for any microphone.",
    },
    VoicePreset {
        id: "bright-clear",
        name: "Bright and clear",
        description: "Extra clarity for dark or muffled microphones.",
    },
    VoicePreset {
        id: "off",
        name: "Off",
        description: "Disable the gate, EQ and compressor. Keep your plugins.",
    },
];

/// Looks up a preset by id.
pub fn voice_preset(id: &str) -> Option<&'static VoicePreset> {
    VOICE_PRESETS.iter().find(|p| p.id == id)
}

fn band(shape: FilterShape, freq: f32, q: f32, gain_db: f32) -> EqBandConfig {
    EqBandConfig::new(shape, freq, q, gain_db)
}

struct Settings {
    eq: Vec<EqBandConfig>,
    gate: Option<GateConfig>,
    compressor: Option<CompressorConfig>,
    deesser: Option<InsertProcessor>,
}

fn gate(threshold_db: f32) -> GateConfig {
    GateConfig {
        enabled: true,
        threshold_db,
        range_db: -40.0,
        attack_ms: 2.0,
        hold_ms: 150.0,
        release_ms: 250.0,
    }
}

fn compressor(threshold_db: f32, ratio: f32, makeup_db: f32) -> CompressorConfig {
    CompressorConfig {
        enabled: true,
        threshold_db,
        ratio,
        knee_db: 6.0,
        attack_ms: 8.0,
        release_ms: 120.0,
        makeup_db,
    }
}

fn deesser(threshold_db: f32, max_reduction_db: f32) -> InsertProcessor {
    InsertProcessor::DeEsser {
        freq: 6_500.0,
        threshold_db,
        max_reduction_db,
        wideband: false,
    }
}

fn settings(id: &str) -> Option<Settings> {
    use FilterShape::*;
    Some(match id {
        // Dynamic microphone with an end-address capsule: lift the low end for
        // warmth, clear the boxy low mids, add presence and a touch of air.
        "fifine-am8-podcaster" => Settings {
            eq: vec![
                band(HighPass, 70.0, 0.707, 0.0),
                band(LowShelf, 120.0, 0.707, 4.0),
                band(Peak, 320.0, 1.0, -2.5),
                band(Peak, 3_200.0, 0.9, 2.0),
                band(HighShelf, 9_000.0, 0.707, 2.5),
            ],
            gate: Some(gate(-45.0)),
            compressor: Some(compressor(-20.0, 3.0, 3.0)),
            deesser: Some(deesser(-28.0, 6.0)),
        },
        "natural" => Settings {
            eq: vec![band(HighPass, 80.0, 0.707, 0.0)],
            gate: None,
            compressor: Some(compressor(-18.0, 2.0, 1.5)),
            deesser: None,
        },
        "broadcast" => Settings {
            eq: vec![
                band(HighPass, 80.0, 0.707, 0.0),
                band(LowShelf, 150.0, 0.707, 1.5),
                band(Peak, 350.0, 1.2, -3.0),
                band(Peak, 3_500.0, 1.0, 2.5),
                band(HighShelf, 10_000.0, 0.707, 2.0),
            ],
            gate: Some(gate(-45.0)),
            compressor: Some(compressor(-22.0, 3.5, 4.0)),
            deesser: Some(deesser(-28.0, 8.0)),
        },
        "bright-clear" => Settings {
            eq: vec![
                band(HighPass, 100.0, 0.707, 0.0),
                band(LowShelf, 200.0, 0.707, -1.0),
                band(Peak, 4_000.0, 0.9, 3.0),
                band(HighShelf, 11_000.0, 0.707, 3.0),
            ],
            gate: Some(gate(-45.0)),
            compressor: Some(compressor(-20.0, 2.5, 2.0)),
            deesser: Some(deesser(-26.0, 8.0)),
        },
        "off" => Settings {
            eq: Vec::new(),
            gate: None,
            compressor: None,
            deesser: None,
        },
        _ => return None,
    })
}

/// The safety limiter every preset installs at the end of the chain.
pub fn safety_limiter() -> InsertProcessor {
    InsertProcessor::Limiter {
        ceiling_db: -1.0,
        release_ms: 60.0,
    }
}

/// Returns `false` without changing the strip if the id is unknown or all
/// slots are occupied by plugins and no limiter would fit.
pub fn apply_voice_preset(strip: &mut StripConfig, id: &str) -> bool {
    let Some(s) = settings(id) else {
        return false;
    };
    let is_plugin = |slot: &InsertSlot| matches!(slot.processor, InsertProcessor::Plugin { .. });
    if strip.inserts.iter().filter(|slot| is_plugin(slot)).count() >= MAX_INSERTS {
        return false;
    }
    strip.eq = EqConfig {
        enabled: !s.eq.is_empty(),
        bands: s.eq,
    };
    strip.gate = s.gate.unwrap_or(GateConfig {
        enabled: false,
        ..strip.gate
    });
    strip.compressor = s.compressor.unwrap_or(CompressorConfig {
        enabled: false,
        ..strip.compressor
    });

    // Rebuild the chain: de-esser first, plugins in their order, limiter last.
    strip.inserts.retain(is_plugin);
    if let Some(d) = s.deesser {
        if strip.inserts.len() < MAX_INSERTS - 1 {
            strip.inserts.insert(0, InsertSlot::new(d));
        }
    }
    strip.inserts.push(InsertSlot::new(safety_limiter()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PluginFormat, Scene};

    fn mic() -> StripConfig {
        Scene::default_console().strips[0].clone()
    }

    #[test]
    fn every_listed_preset_applies_and_validates() {
        for p in VOICE_PRESETS {
            let mut scene = Scene::default_console();
            assert!(apply_voice_preset(&mut scene.strips[0], p.id), "{}", p.id);
            scene.validate().unwrap_or_else(|e| panic!("{}: {e}", p.id));
            let last = scene.strips[0].inserts.last().expect("limiter");
            assert!(matches!(last.processor, InsertProcessor::Limiter { .. }));
        }
        assert!(voice_preset(DEFAULT_VOICE_PRESET).is_some());
    }

    #[test]
    fn unknown_preset_leaves_strip_untouched() {
        let mut s = mic();
        let before = s.clone();
        assert!(!apply_voice_preset(&mut s, "nope"));
        assert_eq!(s, before);
    }

    #[test]
    fn a_full_plugin_chain_survives_preset_changes() {
        let mut s = mic();
        let plugin = InsertSlot::new(InsertProcessor::Plugin {
            format: PluginFormat::Clap,
            id: "reverb".into(),
            name: "Reverb".into(),
            path: "r.clap".into(),
            state: Some("abc".into()),
        });
        s.inserts = vec![plugin.clone(); MAX_INSERTS];
        let before = s.clone();
        assert!(!apply_voice_preset(&mut s, DEFAULT_VOICE_PRESET));
        assert_eq!(s, before);
        s.inserts.pop();
        assert!(apply_voice_preset(&mut s, DEFAULT_VOICE_PRESET));
        assert_eq!(&s.inserts[..MAX_INSERTS - 1], vec![plugin; MAX_INSERTS - 1]);
        assert_eq!(s.inserts.last().unwrap().processor, safety_limiter());
    }

    #[test]
    fn plugins_are_kept_between_deesser_and_limiter() {
        let mut s = mic();
        s.inserts.push(InsertSlot::new(InsertProcessor::Plugin {
            format: PluginFormat::Clap,
            id: "reverb".into(),
            name: "Reverb".into(),
            path: "r.clap".into(),
            state: Some("abc".into()),
        }));
        apply_voice_preset(&mut s, "fifine-am8-podcaster");
        apply_voice_preset(&mut s, "broadcast");
        let kinds: Vec<_> = s
            .inserts
            .iter()
            .map(|i| match i.processor {
                InsertProcessor::DeEsser { .. } => "deesser",
                InsertProcessor::Limiter { .. } => "limiter",
                InsertProcessor::Plugin { .. } => "plugin",
            })
            .collect();
        assert_eq!(kinds, ["deesser", "plugin", "limiter"]);
        apply_voice_preset(&mut s, "off");
        assert!(!s.eq.enabled && !s.gate.enabled && !s.compressor.enabled);
        assert_eq!(s.inserts.len(), 2, "plugin and limiter remain");
    }

    #[test]
    fn podcaster_preset_warms_the_low_end() {
        let mut s = mic();
        apply_voice_preset(&mut s, "fifine-am8-podcaster");
        let shelf =
            s.eq.bands
                .iter()
                .find(|b| b.shape == FilterShape::LowShelf)
                .unwrap();
        assert!(shelf.gain_db > 0.0 && shelf.gain_db <= 6.0);
    }
}
