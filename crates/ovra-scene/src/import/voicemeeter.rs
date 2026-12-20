//! Voicemeeter Banana settings importer.
//!
//! Reads the XML written by Voicemeeter Banana (`*_LastSettings.xml` or an
//! exported preset) and builds an equivalent [`Scene`]. Anything without an
//! Ovra counterpart is reported in [`ImportReport::notes`].

use std::collections::{BTreeMap, HashMap};

use roxmltree::{Document, Node};

use crate::{
    BusConfig, BusKind, CompressorConfig, DeviceRef, EqBandConfig, EqConfig, FilterShape,
    GateConfig, Scene, SceneError, StripConfig, StripKind, FADER_MAX_DB, FADER_MIN_DB,
    SCENE_VERSION,
};

/// Bus ids in Voicemeeter Banana order: A1 to A3, then B1 and B2.
const BUS_IDS: [&str; 5] = ["A1", "A2", "A3", "B1", "B2"];
/// Routing attribute names, in the same order as [`BUS_IDS`].
const ROUTE_ATTRS: [&str; 5] = ["busa", "busa2", "busa3", "busb", "busb2"];

/// Gate threshold at or below which Voicemeeter treats the gate as off.
const GATE_OFF_DB: f32 = -60.0;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("not valid XML: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("not a Voicemeeter settings file (root element is <{0}>)")]
    UnexpectedRoot(String),
    #[error("the imported scene is invalid: {0}")]
    Scene(#[from] SceneError),
}

/// Result of an import: the scene and what could not be carried over.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    pub scene: Scene,
    /// Human-readable list of settings that were approximated or not mapped.
    pub notes: Vec<String>,
}

type Attrs = HashMap<String, String>;

fn attr_f32(a: &Attrs, key: &str) -> Option<f32> {
    a.get(key)?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

fn attr_flag(a: &Attrs, key: &str) -> bool {
    attr_f32(a, key).is_some_and(|v| v != 0.0)
}

fn node_attrs(n: Node<'_, '_>) -> Attrs {
    n.attributes()
        .map(|a| (a.name().to_string(), a.value().to_string()))
        .collect()
}

fn child<'a, 'i>(parent: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    parent.children().find(|c| c.has_tag_name(tag))
}

fn text_of(parent: Node<'_, '_>, tag: &str) -> String {
    child(parent, tag)
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

/// A device name of `-` or an empty name means "no device".
fn device_name(a: Option<&Attrs>) -> Option<String> {
    let name = a?.get("name")?.trim();
    (!name.is_empty() && name != "-").then(|| name.to_string())
}

/// Short display name derived from a device name: the text in the last pair
/// of parentheses (Windows convention), else the whole name.
fn derive_label(device: &str) -> String {
    if let (Some(open), true) = (device.rfind('('), device.ends_with(')')) {
        let inner = device[open + 1..device.len() - 1].trim();
        if !inner.is_empty() {
            return inner.to_string();
        }
    }
    device.to_string()
}

/// Everything of one `<Strip index=N>` family merged: the same tag repeats
/// with different attribute sets, and the gate and compressor live in
/// sibling tags.
#[derive(Default)]
struct StripParams {
    strip: Attrs,
    gate: Attrs,
    comp: Attrs,
}

#[derive(Default)]
struct Collected {
    strips: BTreeMap<usize, StripParams>,
    buses: BTreeMap<usize, Attrs>,
    /// Bus EQ cells of channel 1, keyed by bus index then cell number.
    bus_eq: BTreeMap<usize, BTreeMap<u32, Attrs>>,
}

fn index_of(a: &Attrs) -> Option<usize> {
    a.get("index")?.trim().parse().ok()
}

fn collect(params: Node<'_, '_>) -> Collected {
    let mut out = Collected::default();
    for n in params.children().filter(Node::is_element) {
        let a = node_attrs(n);
        let Some(idx) = index_of(&a) else { continue };
        match n.tag_name().name() {
            "Strip" => out.strips.entry(idx).or_default().strip.extend(a),
            "StripGate" => out.strips.entry(idx).or_default().gate.extend(a),
            "StripComp" => out.strips.entry(idx).or_default().comp.extend(a),
            "Bus" => out.buses.entry(idx).or_default().extend(a),
            _ => {}
        }
    }
    if let Some(eq) = child(params, "VoiceMeeterBUSEQ") {
        for n in eq.children().filter(|c| c.has_tag_name("Bus")) {
            let a = node_attrs(n);
            let (Some(bus), Some(ch), Some(cell)) =
                (index_of(&a), attr_f32(&a, "channel"), attr_f32(&a, "cell"))
            else {
                continue;
            };
            if ch as u32 == 1 && cell >= 1.0 {
                out.bus_eq.entry(bus).or_default().insert(cell as u32, a);
            }
        }
    }
    out
}

fn route_list(a: &Attrs) -> Vec<String> {
    BUS_IDS
        .iter()
        .zip(ROUTE_ATTRS)
        .filter(|(_, attr)| attr_flag(a, attr))
        .map(|(id, _)| (*id).to_string())
        .collect()
}

fn gate_from(p: &StripParams, label: &str, notes: &mut Vec<String>) -> GateConfig {
    let mut gate = GateConfig::default();
    let g = &p.gate;
    let thresin = attr_f32(g, "thresin");
    if let Some(t) = thresin {
        gate.threshold_db = t;
    }
    if let Some(v) = attr_f32(g, "damping") {
        gate.range_db = v;
    }
    if let Some(v) = attr_f32(g, "attack") {
        gate.attack_ms = v;
    }
    if let Some(v) = attr_f32(g, "hold") {
        gate.hold_ms = v;
    }
    if let Some(v) = attr_f32(g, "release") {
        gate.release_ms = v;
    }
    gate.enabled = thresin.is_some_and(|t| t > GATE_OFF_DB);
    // The Audibility knob is a macro that drives the gate threshold. Its
    // exact curve is not reproduced; any positive setting enables the gate.
    if attr_f32(&p.strip, "audibility_g").is_some_and(|v| v > 0.0) {
        if !gate.enabled {
            gate.enabled = true;
        }
        notes.push(format!(
            "{label}: Audibility (gate) is a macro; the gate is enabled with the stored threshold as an approximation"
        ));
    }
    gate
}

fn comp_from(p: &StripParams, label: &str, notes: &mut Vec<String>) -> CompressorConfig {
    let mut c = CompressorConfig::default();
    let a = &p.comp;
    let rate = attr_f32(a, "comprate");
    if let Some(v) = attr_f32(a, "threshold") {
        c.threshold_db = v;
    }
    if let Some(v) = rate {
        c.ratio = v.max(1.0);
    }
    if let Some(v) = attr_f32(a, "knee") {
        // Voicemeeter stores the knee as 0..1; map it onto 0..12 dB.
        c.knee_db = (v * 12.0).clamp(0.0, 24.0);
    }
    if let Some(v) = attr_f32(a, "attack") {
        c.attack_ms = v;
    }
    if let Some(v) = attr_f32(a, "release") {
        c.release_ms = v;
    }
    if let Some(v) = attr_f32(a, "gainout") {
        c.makeup_db = v;
    }
    c.enabled = rate.is_some_and(|r| r > 1.0);
    if attr_f32(&p.strip, "audibility_c").is_some_and(|v| v > 0.0) {
        if !c.enabled {
            c.enabled = true;
        }
        notes.push(format!(
            "{label}: Audibility (compressor) is a macro; the compressor is enabled with the stored settings as an approximation"
        ));
    }
    c
}

/// Bass, mid, and treble gains of a virtual strip as three EQ bands.
fn virtual_strip_eq(a: &Attrs) -> EqConfig {
    let gains = [
        attr_f32(a, "EQGain1").unwrap_or(0.0),
        attr_f32(a, "EQGain2").unwrap_or(0.0),
        attr_f32(a, "EQGain3").unwrap_or(0.0),
    ];
    if gains.iter().all(|g| *g == 0.0) {
        return EqConfig::default();
    }
    EqConfig {
        enabled: true,
        bands: vec![
            EqBandConfig::new(FilterShape::LowShelf, 100.0, 0.707, gains[0]),
            EqBandConfig::new(FilterShape::Peak, 1_000.0, 0.707, gains[1]),
            EqBandConfig::new(FilterShape::HighShelf, 10_000.0, 0.707, gains[2]),
        ],
    }
}

fn eq_shape(kind: i32) -> Option<FilterShape> {
    Some(match kind {
        0 => FilterShape::Peak,
        1 => FilterShape::LowPass,
        2 => FilterShape::HighPass,
        3 => FilterShape::LowShelf,
        4 => FilterShape::HighShelf,
        5 => FilterShape::BandPass,
        6 => FilterShape::Notch,
        _ => return None,
    })
}

fn bus_eq_from(
    bus_attrs: &Attrs,
    cells: Option<&BTreeMap<u32, Attrs>>,
    label: &str,
    notes: &mut Vec<String>,
) -> EqConfig {
    let enabled = attr_flag(bus_attrs, "EQon");
    let mut eq = EqConfig {
        enabled,
        bands: Vec::new(),
    };
    if !enabled {
        return eq;
    }
    for (cell, a) in cells.into_iter().flatten() {
        let kind = attr_f32(a, "EQtype").unwrap_or(0.0) as i32;
        let Some(shape) = eq_shape(kind) else {
            notes.push(format!(
                "{label}: EQ cell {cell} has unsupported filter type {kind} and was skipped"
            ));
            continue;
        };
        let mut band = EqBandConfig::new(
            shape,
            attr_f32(a, "freq").unwrap_or(1_000.0).clamp(10.0, 24_000.0),
            attr_f32(a, "Q").unwrap_or(0.707).max(0.1),
            attr_f32(a, "dblevel").unwrap_or(0.0),
        );
        band.enabled = attr_flag(a, "EQon");
        eq.bands.push(band);
    }
    eq
}

/// Notes for sections that are never imported.
fn note_unmapped_sections(
    root: Node<'_, '_>,
    params: Option<Node<'_, '_>>,
    notes: &mut Vec<String>,
) {
    if let Some(vban) = child(root, "VBANConfiguration") {
        let active = vban
            .descendants()
            .filter(|n| n.is_element())
            .filter(|n| n.attribute("status").is_some_and(|s| s.trim() != "0"))
            .count();
        notes.push(format!(
            "VBAN network streams are not imported ({active} active entries in the file)"
        ));
    }
    if let Some(midi) = child(root, "VoiceMeeterMidiMap") {
        let bound = midi
            .children()
            .filter(|n| n.has_tag_name("MidiMapItem"))
            .filter(|n| {
                (1..=6).any(|i| {
                    n.attribute(format!("b{i}").as_str())
                        .is_some_and(|v| v.trim() != "00" && v.trim() != "0")
                })
            })
            .count();
        notes.push(format!(
            "MIDI mapping is not imported ({bound} bound controls in the file)"
        ));
    }
    if child(root, "VoiceMeeterRecorder").is_some() {
        notes.push("Recorder settings (tape deck, arm flags, directory) are not imported".into());
    }
    let Some(params) = params else { return };
    if let Some(p) = child(params, "PatchInsert") {
        let used = p
            .attributes()
            .any(|a| a.name() != "mode" && a.value().trim() != "0")
            || p.attribute("mode").is_some_and(|m| m.trim() != "0");
        if used {
            notes.push(
                "ASIO patch insert routing is not imported; use Ovra inserts or plugin slots instead".into(),
            );
        }
    }
    if let Some(p) = child(params, "PatchComposite") {
        if p.attribute("mode").is_some_and(|m| m.trim() != "0") {
            notes.push("Composite (channel patch) mode is not imported".into());
        }
    }
}

/// Imports a Voicemeeter Banana settings file.
pub fn from_voicemeeter_xml(xml: &str) -> Result<ImportReport, ImportError> {
    let doc = Document::parse(xml)?;
    let root = doc.root_element();
    if root.tag_name().name() != "VBAudioVoicemeeterSettings" {
        return Err(ImportError::UnexpectedRoot(
            root.tag_name().name().to_string(),
        ));
    }
    let mut notes: Vec<String> = Vec::new();

    let devcfg = child(root, "VoiceMeeterDeviceConfiguration");
    let params = child(root, "VoiceMeeterParameters");
    let collected = params.map(collect).unwrap_or_default();

    let mut in_dev: HashMap<usize, Attrs> = HashMap::new();
    let mut out_dev: HashMap<usize, Attrs> = HashMap::new();
    let mut option_dev = Attrs::new();
    if let Some(dc) = devcfg {
        for n in dc.children().filter(Node::is_element) {
            let a = node_attrs(n);
            match n.tag_name().name() {
                "InputDev" => {
                    if let Some(i) = index_of(&a) {
                        in_dev.insert(i, a);
                    }
                }
                "OutputDev" => {
                    if let Some(i) = index_of(&a) {
                        out_dev.insert(i, a);
                    }
                }
                "OptionDev" => option_dev = a,
                _ => {}
            }
        }
    }

    let label = |tag: &str| params.map(|p| text_of(p, tag)).unwrap_or_default();
    let empty_strip = StripParams::default();
    let mut strips: Vec<StripConfig> = Vec::new();

    for i in 1..=5usize {
        let p = collected.strips.get(&i).unwrap_or(&empty_strip);
        let hardware = i <= 3;
        let (id, kind, tag) = if hardware {
            (
                format!("hw-{i}"),
                StripKind::Hardware,
                format!("LabelStrip{i}"),
            )
        } else {
            (
                format!("virtual-{}", i - 3),
                StripKind::Virtual,
                format!("LabelVirtualStrip{}", i - 3),
            )
        };
        let device = if hardware {
            device_name(in_dev.get(&i))
        } else {
            None
        };
        let fallback = if hardware {
            device
                .as_deref()
                .map(derive_label)
                .unwrap_or_else(|| format!("Hardware Input {i}"))
        } else if i == 4 {
            "Voicemeeter Input".to_string()
        } else {
            "Voicemeeter AUX".to_string()
        };
        let user_label = label(&tag);
        let name = if user_label.is_empty() {
            fallback
        } else {
            user_label
        };

        let mut s = StripConfig::new(&id, &name, kind);
        if hardware {
            if let Some(d) = device {
                s.device = Some(DeviceRef::named(d));
            } else {
                notes.push(format!(
                    "{name}: no input device assigned in Voicemeeter; the strip is kept without a device"
                ));
            }
        }
        if let Some(g) = attr_f32(&p.strip, "dblevel") {
            s.gain_db = g.clamp(FADER_MIN_DB, FADER_MAX_DB);
        }
        s.mute = attr_flag(&p.strip, "mute");
        s.solo = attr_flag(&p.strip, "solo");
        s.mono = attr_flag(&p.strip, "mono");
        s.routes = route_list(&p.strip);
        s.gate = gate_from(p, &name, &mut notes);
        s.compressor = comp_from(p, &name, &mut notes);
        if !hardware {
            s.eq = virtual_strip_eq(&p.strip);
        }

        for (key, what) in [
            ("muc", "mute-to-C"),
            ("karaoke", "karaoke mode"),
            ("stripmode", "strip mixing mode"),
        ] {
            if attr_flag(&p.strip, key) {
                notes.push(format!("{name}: {what} is not imported"));
            }
        }
        let panner_used = [
            "ColorPanelx",
            "ColorPanely",
            "ModPanelx",
            "ModPanely",
            "Panel3Dx",
            "Panel3Dy",
        ]
        .iter()
        .any(|k| attr_f32(&p.strip, k).is_some_and(|v| v.abs() > 1e-6));
        if panner_used {
            notes.push(format!(
                "{name}: panner position (Color, Mod, 3D panel or Intellipan) is not imported; pan is centered"
            ));
        }
        strips.push(s);
    }

    let empty_attrs = Attrs::new();
    let mut buses: Vec<BusConfig> = Vec::new();
    for (n, id) in BUS_IDS.iter().enumerate() {
        let i = n + 1;
        let physical = i <= 3;
        let tag = if physical {
            format!("LabelBus{i}")
        } else {
            format!("LabelVirtualBus{}", i - 3)
        };
        let dev = if physical {
            device_name(out_dev.get(&i))
        } else {
            None
        };
        let user_label = label(&tag);
        let name = if !user_label.is_empty() {
            user_label
        } else if let Some(d) = &dev {
            derive_label(d)
        } else {
            (*id).to_string()
        };
        let kind = if physical {
            BusKind::Physical
        } else {
            BusKind::Virtual
        };
        let mut b = BusConfig::new(id, &name, kind);
        let a = collected.buses.get(&i).unwrap_or(&empty_attrs);
        if physical {
            if let Some(d) = dev {
                b.device = Some(DeviceRef::named(d));
            } else {
                notes.push(format!(
                    "Bus {id}: no output device assigned in Voicemeeter; the bus is kept without a device"
                ));
            }
        }
        if let Some(g) = attr_f32(a, "dblevel") {
            b.gain_db = g.clamp(FADER_MIN_DB, FADER_MAX_DB);
        }
        b.mute = attr_flag(a, "mute");
        b.mono = attr_flag(a, "mono");
        b.eq = bus_eq_from(a, collected.bus_eq.get(&i), id, &mut notes);
        if attr_f32(a, "BusMode").is_some_and(|m| m != 0.0) {
            notes.push(format!(
                "Bus {id}: bus mode (Mix, Repeat, Composite and similar) is not imported"
            ));
        }
        buses.push(b);
    }

    note_unmapped_sections(root, params, &mut notes);
    notes.push(
        "Per-strip and per-bus limiter thresholds and bus delay or trim values are not imported"
            .into(),
    );

    let mut scene = Scene {
        version: SCENE_VERSION,
        name: "Imported from Voicemeeter Banana".into(),
        engine: crate::EngineConfig::default(),
        strips,
        buses,
        snapshots: Vec::new(),
    };
    if let Some(frames) = attr_f32(&option_dev, "wdm").filter(|v| *v >= 16.0 && *v <= 16_384.0) {
        scene.engine.buffer_frames = frames as u32;
    }
    if attr_f32(&option_dev, "asio").is_some_and(|v| v > 0.0) {
        notes.push("ASIO buffer settings are not imported; the WDM buffer size is used".into());
    }
    notes.push(
        "Consider marking the bus that feeds a communication or call application as a privacy bus; \
         Voicemeeter has no equivalent, so no bus was marked automatically"
            .into(),
    );

    scene.validate()?;
    Ok(ImportReport { scene, notes })
}
