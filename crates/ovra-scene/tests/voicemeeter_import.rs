use ovra_scene::import::voicemeeter::from_voicemeeter_xml;
use ovra_scene::{BusKind, FilterShape, StripKind};

const FIXTURE: &str = include_str!("fixtures/voicemeeter_banana.xml");

fn strip<'a>(s: &'a ovra_scene::Scene, id: &str) -> &'a ovra_scene::StripConfig {
    &s.strips[s.strip_index(id).unwrap()]
}

#[test]
fn fixture_imports_and_validates() {
    let r = from_voicemeeter_xml(FIXTURE).unwrap();
    r.scene.validate().unwrap();
    assert_eq!(r.scene.strips.len(), 5);
    assert_eq!(r.scene.buses.len(), 5);
    assert_eq!(r.scene.engine.buffer_frames, 256);
    // Round trip through TOML.
    let toml = r.scene.to_toml().unwrap();
    assert_eq!(ovra_scene::Scene::from_toml(&toml).unwrap(), r.scene);
    assert!(r.notes.iter().any(|n| n.contains("VBAN")));
    assert!(r.notes.iter().any(|n| n.contains("MIDI")));
    assert!(r.notes.iter().any(|n| n.contains("Recorder")));
    assert!(r.notes.iter().any(|n| n.contains("privacy")));
}

#[test]
fn fixture_strips() {
    let s = from_voicemeeter_xml(FIXTURE).unwrap().scene;
    let s1 = strip(&s, "hw-1");
    assert_eq!(s1.name, "Fifine am8");
    assert_eq!(s1.kind, StripKind::Hardware);
    assert!(s1.routes.is_empty());
    let s2 = strip(&s, "hw-2");
    assert_eq!(s2.name, "Corsair Void Elite");
    assert_eq!(s2.gain_db, 12.0);
    assert_eq!(s2.routes, vec!["A1", "B1"]);
    let s3 = strip(&s, "hw-3");
    assert_eq!(
        s3.device.as_ref().unwrap().name,
        "CABLE Output (VB-Audio Virtual Cable)"
    );
    assert_eq!(s3.name, "VB-Audio Virtual Cable");
    assert_eq!(s3.routes, vec!["A1"]);
    assert_eq!(strip(&s, "virtual-1").name, "Voicemeeter Input");
    assert_eq!(strip(&s, "virtual-2").name, "Voicemeeter AUX");
    assert_eq!(strip(&s, "virtual-1").kind, StripKind::Virtual);
}

#[test]
fn fixture_gates_and_compressors() {
    let s = from_voicemeeter_xml(FIXTURE).unwrap().scene;
    let g1 = strip(&s, "hw-1").gate;
    assert!(g1.enabled);
    assert_eq!(g1.threshold_db, -30.8);
    assert_eq!(g1.hold_ms, 136.0);
    assert_eq!(strip(&s, "hw-2").gate.threshold_db, -37.4);
    assert!(strip(&s, "hw-2").gate.enabled);
    assert!(!strip(&s, "hw-3").gate.enabled);
    assert!(!strip(&s, "hw-1").compressor.enabled);
}

#[test]
fn fixture_buses() {
    let r = from_voicemeeter_xml(FIXTURE).unwrap();
    let b = &r.scene.buses;
    assert_eq!(b[0].id, "A1");
    assert_eq!(b[0].kind, BusKind::Physical);
    assert_eq!(
        b[0].device.as_ref().unwrap().name,
        "Headset Earphone (CORSAIR VOID ELITE Wireless Gaming Dongle)"
    );
    assert!(b[1].device.is_none() && b[2].device.is_none());
    assert_eq!(b[3].kind, BusKind::Virtual);
    assert!(b[3].device.is_none() && b[4].device.is_none());
    assert!(b.iter().all(|x| !x.privacy));
}

const MINI: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<VBAudioVoicemeeterSettings>
<VoiceMeeterDeviceConfiguration>
  <OptionDev wdm='128' />
  <InputDev index='1' name="-" />
  <InputDev index='2' name="Mic (Test)" />
  <OutputDev index='1' name="Speakers (Test)" />
</VoiceMeeterDeviceConfiguration>
<VoiceMeeterParameters>
  <Strip index='1' mute='1' solo='0' mono='1' busa='1' busb='1' dblevel='-6.50' />
  <Strip index='1' busa2='1' busb2='1' paneltype='1' audibility_g='3.0' />
  <Strip index='4' dblevel='99' busa3='1' />
  <Strip index='4' EQGain1='3.0' EQGain2='0.0' EQGain3='-2.0' />
  <StripComp index='2' comprate='3.0' threshold='-20' knee='0.5' gainout='2' attack='5' release='100' />
  <Bus index='1' mute='1' mono='1' EQon='1' dblevel='-3' />
  <VoiceMeeterBUSEQ>
    <Bus index='1' channel='1' cell='2' EQon='1' EQtype='3' dblevel='2.5' freq='200' Q='0.7' />
    <Bus index='1' channel='1' cell='1' EQon='0' EQtype='0' dblevel='1' freq='50' Q='3' />
    <Bus index='1' channel='2' cell='1' EQon='1' EQtype='0' dblevel='9' freq='50' Q='3' />
  </VoiceMeeterBUSEQ>
</VoiceMeeterParameters>
</VBAudioVoicemeeterSettings>"#;

#[test]
fn routing_attributes_merge_across_tags() {
    let r = from_voicemeeter_xml(MINI).unwrap();
    let s = &r.scene;
    let s1 = strip(s, "hw-1");
    assert_eq!(s1.routes, vec!["A1", "A2", "B1", "B2"]);
    assert!(s1.mute && s1.mono && !s1.solo);
    assert_eq!(s1.gain_db, -6.5);
    // Audibility macro enables the gate and is noted.
    assert!(s1.gate.enabled);
    assert!(r.notes.iter().any(|n| n.contains("Audibility")));
    assert_eq!(s.engine.buffer_frames, 128);
}

#[test]
fn dash_device_means_no_device() {
    let r = from_voicemeeter_xml(MINI).unwrap();
    let s1 = strip(&r.scene, "hw-1");
    assert!(s1.device.is_none());
    assert_eq!(s1.name, "Hardware Input 1");
    assert_eq!(strip(&r.scene, "hw-2").name, "Test");
    assert!(r.notes.iter().any(|n| n.contains("no input device")));
    assert!(r.notes.iter().any(|n| n.contains("Bus A2")));
}

#[test]
fn virtual_strip_eq_gain_clamp_and_comp() {
    let s = from_voicemeeter_xml(MINI).unwrap().scene;
    let v = strip(&s, "virtual-1");
    assert_eq!(v.gain_db, 12.0);
    assert_eq!(v.routes, vec!["A3"]);
    assert!(v.eq.enabled);
    assert_eq!(v.eq.bands.len(), 3);
    assert_eq!(v.eq.bands[0].shape, FilterShape::LowShelf);
    assert_eq!(v.eq.bands[2].gain_db, -2.0);
    let c = strip(&s, "hw-2").compressor;
    assert!(c.enabled);
    assert_eq!(c.ratio, 3.0);
    assert_eq!(c.threshold_db, -20.0);
}

#[test]
fn bus_eq_uses_channel_one_only() {
    let s = from_voicemeeter_xml(MINI).unwrap().scene;
    let a1 = &s.buses[0];
    assert!(a1.mute && a1.mono);
    assert_eq!(a1.gain_db, -3.0);
    assert!(a1.eq.enabled);
    assert_eq!(a1.eq.bands.len(), 2);
    assert_eq!(a1.eq.bands[0].freq, 50.0);
    assert!(!a1.eq.bands[0].enabled);
    assert_eq!(a1.eq.bands[1].shape, FilterShape::LowShelf);
    assert_eq!(a1.eq.bands[1].gain_db, 2.5);
}

#[test]
fn malformed_xml_is_an_error() {
    assert!(from_voicemeeter_xml("<VBAudioVoicemeeterSettings><oops>").is_err());
    assert!(from_voicemeeter_xml("").is_err());
    assert!(from_voicemeeter_xml("<other/>").is_err());
}
