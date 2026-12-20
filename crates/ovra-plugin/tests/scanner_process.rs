//! Exercises the real `ovra-scan` helper binary on harmless inputs, and, when
//! asked with `--ignored`, on real plugins from `OVRA_TEST_PLUGINS`.

use ovra_plugin::scan::{scan_out_of_process_with, OopOptions};
use ovra_plugin::PluginError;
use std::path::PathBuf;
use std::time::Duration;

fn options(timeout_ms: u64) -> OopOptions {
    OopOptions {
        exe: Some(PathBuf::from(env!("CARGO_BIN_EXE_ovra-scan"))),
        timeout: Duration::from_millis(timeout_ms),
    }
}

#[test]
fn garbage_file_is_reported_not_fatal() {
    let tmp = tempfile::tempdir().unwrap();
    let f = tmp.path().join("garbage.clap");
    std::fs::write(&f, b"this is not a library").unwrap();
    let err = scan_out_of_process_with(&f, &options(10_000)).unwrap_err();
    assert!(matches!(err, PluginError::Scanner(_)), "{err}");
}

#[test]
fn missing_helper_is_an_error() {
    let o = OopOptions {
        exe: Some(PathBuf::from("definitely-not-here-ovra-scan")),
        timeout: Duration::from_secs(1),
    };
    assert!(scan_out_of_process_with(std::path::Path::new("x.clap"), &o).is_err());
}

/// `OVRA_TEST_PLUGINS` holds files separated like PATH. Run with
/// `cargo test -p ovra-plugin -- --ignored`.
#[test]
#[ignore = "loads real third-party plugins"]
fn real_plugins_scan_and_process() {
    use ovra_plugin::{PluginInstance, ProcessConfig};
    let Some(list) = std::env::var_os("OVRA_TEST_PLUGINS") else {
        eprintln!("OVRA_TEST_PLUGINS not set; nothing to do");
        return;
    };
    for file in std::env::split_paths(&list) {
        let found = scan_out_of_process_with(&file, &options(10_000)).unwrap();
        let fx = found.iter().find(|d| d.is_effect).expect("an effect");
        let mut p = PluginInstance::load(fx, ProcessConfig::new(48_000.0, 256)).unwrap();
        let mut l = vec![0.0f32; 256];
        l[0] = 1.0;
        let mut r = l.clone();
        for _ in 0..50 {
            p.process(&mut [&mut l, &mut r]);
            assert!(l.iter().all(|s| s.is_finite()));
            l.fill(0.0);
            r.fill(0.0);
        }
    }
}
