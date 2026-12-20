//! Hosts the fixture CLAP plugin statically linked into the test binary.
//! No dynamic loading and no real plugins are involved, so this is safe to run
//! by default.

mod support {
    pub mod gain_clap;
}

use clack_host::prelude::PluginEntry;
use clack_plugin::prelude::SinglePluginEntry;
use ovra_plugin::clap;
use ovra_plugin::{InsertProcessor, PluginDescriptor, PluginFormat, ProcessConfig};
use support::gain_clap::*;

fn descriptor() -> PluginDescriptor {
    PluginDescriptor {
        format: PluginFormat::Clap,
        id: GAIN_PLUGIN_ID.into(),
        name: "Ovra Test Gain".into(),
        vendor: "Ovra".into(),
        version: String::new(),
        path: "in-process.clap".into(),
        categories: vec![],
        is_effect: true,
        is_instrument: false,
    }
}

fn load() -> (clap::ClapControl, clap::ClapProcessor) {
    let entry =
        PluginEntry::load_from_clack::<SinglePluginEntry<GainPlugin>>(c"in-process.clap").unwrap();
    clap::load_from_entry(entry, descriptor(), ProcessConfig::new(48_000.0, 64)).unwrap()
}

fn run(p: &mut clap::ClapProcessor, input: f32, len: usize) -> (Vec<f32>, Vec<f32>) {
    let mut l = vec![input; len];
    let mut r = vec![-input; len];
    p.process(&mut [&mut l, &mut r]);
    (l, r)
}

#[test]
fn processes_and_applies_gain_param() {
    let (mut control, mut proc) = load();
    let (l, r) = run(&mut proc, 0.5, 200); // 200 > 64: exercises block splitting
    assert!(l.iter().all(|&s| s == 0.5));
    assert!(r.iter().all(|&s| s == -0.5));

    let params = control.params();
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].id, GAIN_PARAM_ID);
    assert_eq!(params[0].name, "Gain");
    assert_eq!(
        (params[0].min, params[0].max, params[0].default),
        (0.0, 2.0, 1.0)
    );
    assert!(params[0].automatable);

    assert!(control.set_param(GAIN_PARAM_ID, 2.0));
    assert!(!control.set_param(12345, 1.0));
    let (l, _) = run(&mut proc, 0.25, 64);
    assert!(l.iter().all(|&s| s == 0.5));
    assert_eq!(control.param_value(GAIN_PARAM_ID), Some(2.0));
    control.close(proc);
}

#[test]
fn state_roundtrip_and_latency() {
    let (mut control, mut proc) = load();
    assert_eq!(control.latency_samples(), GAIN_LATENCY);
    assert_eq!(proc.latency_samples(), GAIN_LATENCY);

    control.set_param(GAIN_PARAM_ID, 0.5);
    run(&mut proc, 1.0, 16);
    let state = control.save_state().unwrap();
    assert_eq!(state, 0.5f32.to_le_bytes());

    let (mut control2, mut proc2) = load();
    control2.load_state(&state).unwrap();
    let (l, _) = run(&mut proc2, 1.0, 16);
    assert!(l.iter().all(|&s| s == 0.5));
    control.close(proc);
    control2.close(proc2);
}

#[test]
fn unknown_plugin_id_is_reported() {
    let entry =
        PluginEntry::load_from_clack::<SinglePluginEntry<GainPlugin>>(c"in-process.clap").unwrap();
    let mut d = descriptor();
    d.id = "does.not.exist".into();
    let err = clap::load_from_entry(entry, d, ProcessConfig::new(48_000.0, 64)).unwrap_err();
    assert!(
        matches!(err, ovra_plugin::PluginError::NotFound(_)),
        "{err}"
    );
}

#[test]
fn processor_can_move_to_another_thread() {
    let (control, mut proc) = load();
    let handle = std::thread::spawn(move || {
        let (l, _) = run(&mut proc, 0.1, 128);
        assert!(l.iter().all(|&s| (s - 0.1).abs() < 1e-6));
        proc
    });
    let proc = handle.join().unwrap();
    control.close(proc);
}
