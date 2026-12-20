//! `ovra-scan <plugin path>`: load one plugin file in isolation and print its
//! descriptors as a tagged JSON line on stdout.
//!
//! Exit code is 0 whenever a result line was printed (success or reported
//! error). A crash or hang is detected by the parent through the exit status
//! and the timeout, which is the whole point of running this out of process.

use ovra_plugin::scan::{ScanMessage, RESULT_PREFIX};
use ovra_plugin::{clap, vst3, PluginError, PluginFormat};
use std::io::Write;
use std::path::PathBuf;

fn scan(path: &std::path::Path) -> Result<Vec<ovra_plugin::PluginDescriptor>, PluginError> {
    match PluginFormat::from_path(path) {
        Some(PluginFormat::Clap) => clap::scan_file(path),
        Some(PluginFormat::Vst3) => vst3::scan_file(path),
        None => Err(PluginError::Unsupported(format!(
            "unknown plugin extension: {}",
            path.display()
        ))),
    }
}

fn main() {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: ovra-scan <plugin.clap|plugin.vst3>");
        std::process::exit(2);
    };
    let outcome = std::panic::catch_unwind(|| scan(&path));
    let message = match outcome {
        Ok(Ok(d)) => ScanMessage::Ok(d),
        Ok(Err(e)) => ScanMessage::Error(e.to_string()),
        Err(_) => ScanMessage::Error("scanner panicked".into()),
    };
    let json = serde_json::to_string(&message).expect("descriptors serialize");
    let mut out = std::io::stdout().lock();
    // Leading newline: a plugin may have left a partial line on stdout.
    let _ = writeln!(out, "\n{RESULT_PREFIX}{json}");
    let _ = out.flush();
    // Skip plugin static destructors, a common source of crashes at exit.
    std::process::exit(0);
}
