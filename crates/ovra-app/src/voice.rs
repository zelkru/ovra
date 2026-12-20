//! Desktop voice tuning and first-run defaults.
//!
//! Both pickers use the scene catalog. Applying the desktop tuning preserves
//! existing insert settings and dynamics timing. See docs/architecture/voice-presets.md.

pub use ovra_scene::presets::VOICE_PRESETS;
use ovra_scene::{
    presets::{safety_limiter, DEFAULT_VOICE_PRESET},
    EqBandConfig, FilterShape, InsertProcessor, InsertSlot, Scene, StripConfig, StripKind,
};

pub fn is_limiter(p: &InsertProcessor) -> bool {
    matches!(p, InsertProcessor::Limiter { .. })
}

fn is_deesser(p: &InsertProcessor) -> bool {
    matches!(p, InsertProcessor::DeEsser { .. })
}

/// Makes sure the strip has a limiter insert.
pub fn ensure_limiter(strip: &mut StripConfig) {
    if !strip.inserts.iter().any(|s| is_limiter(&s.processor)) {
        strip.inserts.push(InsertSlot::new(safety_limiter()));
    }
}

/// Applies a preset to a strip. Returns false for an unknown id.
pub fn apply_voice_preset(strip: &mut StripConfig, id: &str) -> bool {
    use FilterShape::*;
    let band = |shape, f, q, g| EqBandConfig::new(shape, f, q, g);
    let (bands, gate_thr, comp): (Vec<EqBandConfig>, f32, Option<(f32, f32, f32)>) = match id {
        "fifine-am8-podcaster" => (
            vec![
                band(HighPass, 80.0, 0.707, 0.0),
                band(LowShelf, 130.0, 0.7, 3.0),
                band(Peak, 320.0, 1.0, -2.0),
                band(Peak, 3_500.0, 1.0, 2.0),
                band(HighShelf, 10_000.0, 0.7, 1.5),
            ],
            -52.0,
            Some((-20.0, 3.0, 3.0)),
        ),
        "natural" => (
            vec![band(HighPass, 70.0, 0.707, 0.0)],
            -58.0,
            Some((-24.0, 2.0, 1.0)),
        ),
        "broadcast" => (
            vec![
                band(HighPass, 90.0, 0.707, 0.0),
                band(LowShelf, 140.0, 0.7, 2.0),
                band(Peak, 4_000.0, 1.0, 1.5),
            ],
            -50.0,
            Some((-22.0, 4.0, 4.0)),
        ),
        "bright-clear" => (
            vec![
                band(HighPass, 100.0, 0.707, 0.0),
                band(Peak, 3_000.0, 1.0, 3.0),
                band(HighShelf, 9_000.0, 0.7, 2.5),
            ],
            -52.0,
            Some((-22.0, 3.0, 2.0)),
        ),
        "off" => (Vec::new(), -60.0, None),
        _ => return false,
    };
    strip.eq.bands = bands;
    strip.eq.enabled = !strip.eq.bands.is_empty();
    strip.gate.enabled = id != "off";
    strip.gate.threshold_db = gate_thr;
    match comp {
        Some((t, r, m)) => {
            strip.compressor.enabled = true;
            strip.compressor.threshold_db = t;
            strip.compressor.ratio = r;
            strip.compressor.makeup_db = m;
        }
        None => strip.compressor.enabled = false,
    }
    if id != "off" && !strip.inserts.iter().any(|s| is_deesser(&s.processor)) {
        if let Some(processor) = crate::inserts::builtin("de-esser") {
            strip.inserts.push(InsertSlot::new(processor));
        }
    }
    ensure_limiter(strip);
    true
}

/// The scene used on first launch: the default console with the first mic
/// monitored on the headphones, voice preset applied, and limiters on.
pub fn first_run_scene() -> (Scene, Vec<(String, String)>) {
    let mut scene = Scene::default_console();
    let mut applied = Vec::new();
    let has_a1 = scene.buses.iter().any(|b| b.id == "A1");
    let mut first = true;
    for s in scene
        .strips
        .iter_mut()
        .filter(|s| s.kind == StripKind::Hardware)
    {
        if first {
            first = false;
            if has_a1 && !s.routes.iter().any(|r| r == "A1") {
                s.routes.insert(0, "A1".into());
            }
            if apply_voice_preset(s, DEFAULT_VOICE_PRESET) {
                applied.push((s.id.clone(), DEFAULT_VOICE_PRESET.to_owned()));
            }
        }
        ensure_limiter(s);
    }
    (scene, applied)
}

/// Id of the headphone bus: "A1" when present, else the first physical bus.
pub fn headphone_bus(scene: &Scene) -> Option<usize> {
    scene.buses.iter().position(|b| b.id == "A1").or_else(|| {
        scene
            .buses
            .iter()
            .position(|b| b.kind == ovra_scene::BusKind::Physical)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_catalogue_has_the_required_ids() {
        for id in [
            "fifine-am8-podcaster",
            "natural",
            "broadcast",
            "bright-clear",
            "off",
        ] {
            assert!(VOICE_PRESETS.iter().any(|p| p.id == id), "{id}");
        }
    }

    #[test]
    fn every_picker_entry_has_desktop_tuning() {
        for preset in VOICE_PRESETS {
            let mut scene = Scene::default_console();
            assert!(
                apply_voice_preset(&mut scene.strips[0], preset.id),
                "{}",
                preset.id
            );
            scene.validate().unwrap();
        }
        assert_eq!(Some(safety_limiter()), crate::inserts::builtin("limiter"));
    }

    #[test]
    fn desktop_presets_keep_user_timing_and_existing_inserts() {
        let mut s = StripConfig::new("m", "Mic", StripKind::Hardware);
        s.gate.hold_ms = 91.0;
        s.compressor.attack_ms = 15.0;
        assert!(apply_voice_preset(&mut s, DEFAULT_VOICE_PRESET));
        assert_eq!(s.gate.threshold_db, -52.0);
        assert_eq!(s.eq.bands[0].freq, 80.0);
        assert_eq!(s.eq.bands[1].gain_db, 3.0);
        s.inserts[0].bypass = true;
        s.inserts[1].mix = 0.75;
        let chain = s.inserts.clone();
        for id in ["off", "natural", "broadcast", "bright-clear"] {
            assert!(apply_voice_preset(&mut s, id));
            assert_eq!(s.gate.hold_ms, 91.0);
            assert_eq!(s.compressor.attack_ms, 15.0);
            assert_eq!(s.inserts, chain);
        }
    }

    #[test]
    fn applying_a_preset_adds_limiter_and_unknown_ids_fail() {
        let mut s = StripConfig::new("m", "Mic", StripKind::Hardware);
        assert!(apply_voice_preset(&mut s, "natural"));
        assert!(s.inserts.iter().any(|i| is_limiter(&i.processor)));
        assert!(!apply_voice_preset(&mut s, "nope"));
        assert!(apply_voice_preset(&mut s, "natural"));
        assert_eq!(
            s.inserts
                .iter()
                .filter(|i| is_limiter(&i.processor))
                .count(),
            1
        );
    }

    #[test]
    fn first_run_monitors_the_first_mic_and_limits_every_mic() {
        let (scene, applied) = first_run_scene();
        let mic = &scene.strips[0];
        assert!(mic.routes.iter().any(|r| r == "A1"));
        assert_eq!(applied.len(), 1);
        for s in scene
            .strips
            .iter()
            .filter(|s| s.kind == StripKind::Hardware)
        {
            assert!(s.inserts.iter().any(|i| is_limiter(&i.processor)));
        }
        assert!(scene.validate().is_ok());
    }

    #[test]
    fn headphone_bus_is_a1() {
        let scene = Scene::default_console();
        assert_eq!(headphone_bus(&scene), Some(0));
    }
}
