//! Scan this machine for CLAP and VST3 plugins (or take a file directly), load
//! an audio effect, push a 1 kHz burst through it, check for a reverb tail and
//! NaNs, and round trip its state.
//!
//! ```text
//! cargo run -p ovra-plugin --example plugin_probe -- [--search DIRS] [--path FILE] [--name TEXT] [--format clap|vst3] [--list-only] [--editor [--secs N]]
//! ```
//!
//! `--search` adds search directories (same as the `OVRA_PLUGIN_PATH`
//! environment variable; separator `;` on Windows, `:` elsewhere).
//! `--editor` opens the plugin editor window for `--secs N` seconds (default 5)
//! while pumping window messages and feeding silence through the plugin, then
//! closes it and checks that processing and state saving still work.
//! `--path` skips scanning and describes that file directly (a `.clap`, a
//! `.vst3` bundle, or the binary inside one).
//! Loading real plugins can crash: this is a manual tool, not a test.

use ovra_plugin::scan::{describe_file_default, Scanner, ScannerOptions};
use ovra_plugin::{PluginDescriptor, PluginFormat, PluginInstance, ProcessConfig};
use std::path::PathBuf;

const SAMPLE_RATE: f64 = 48_000.0;
const BLOCK: usize = 256;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let list_only = args.iter().any(|a| a == "--list-only");
    let mut options = ScannerOptions::default();
    if let Some(extra) = value("--search") {
        // Equivalent to exporting OVRA_PLUGIN_PATH.
        let mut roots = Vec::new();
        for format in [PluginFormat::Vst3, PluginFormat::Clap] {
            roots.extend(ovra_plugin::scan::search_paths(format));
        }
        roots.extend(std::env::split_paths(&extra));
        options.roots = Some(roots);
    }
    let format_filter = value("--format").map(|f| f.to_lowercase());

    let candidates: Vec<PluginDescriptor> = if let Some(path) = value("--path") {
        match describe_file_default(&PathBuf::from(&path)) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("cannot describe {path}: {e}");
                std::process::exit(1);
            }
        }
    } else {
        let state = std::env::temp_dir().join("ovra-probe");
        let mut scanner = Scanner::open(&state, options);
        let report = scanner.scan(&[PluginFormat::Vst3, PluginFormat::Clap]);
        let _ = scanner.save();
        println!(
            "scan: {} classes ({} cached, {} moduleinfo, {} scanned out-of-process, {} blocked, {} failed)",
            report.descriptors.len(),
            report.from_cache,
            report.from_moduleinfo,
            report.scanned,
            report.blocked.len(),
            report.failed.len()
        );
        for (p, why) in report.failed.iter().chain(report.blocked.iter()) {
            println!("  skipped {}: {why}", p.display());
        }
        report.descriptors
    };

    for d in &candidates {
        println!(
            "  [{:?}] {} / {} ({}) effect={} id={}",
            d.format,
            d.vendor,
            d.name,
            d.path.display(),
            d.is_effect,
            d.id
        );
    }
    if list_only {
        return;
    }

    let Some(target) = candidates.iter().find(|d| {
        d.is_effect
            && value("--name").is_none_or(|w| d.name.to_lowercase().contains(&w.to_lowercase()))
            && format_filter
                .as_ref()
                .is_none_or(|f| d.format.extension() == f)
    }) else {
        println!("no matching effect plugin found; nothing to instantiate");
        return;
    };

    println!("instantiating {:?}: {}", target.format, target.name);
    let config = ProcessConfig::new(SAMPLE_RATE, BLOCK as u32);
    let mut plugin = match PluginInstance::load(target, config) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("load failed: {e}");
            std::process::exit(1);
        }
    };
    let params = plugin.control().params();
    println!(
        "latency: {} samples, parameters: {}",
        plugin.latency_samples(),
        params.len()
    );
    for p in params.iter().take(8) {
        println!("  param {} {:?} default {}", p.id, p.name, p.default);
    }
    if args.iter().any(|a| a == "--editor") {
        let secs = value("--secs").and_then(|s| s.parse().ok()).unwrap_or(5.0);
        run_editor(&mut plugin, &target.name, target.format, secs);
    }
    run_tests(&mut plugin);
    println!("ok");
}

fn run_tests(plugin: &mut PluginInstance) {
    // 10 ms 1 kHz burst, then silence: a reverb must keep ringing.
    let burst = (SAMPLE_RATE * 0.01) as usize;
    let total = (SAMPLE_RATE * 2.0) as usize;
    let render = |plugin: &mut PluginInstance| -> (f32, f32, bool) {
        plugin.reset();
        let mut tail_energy = 0.0f64;
        let mut peak = 0.0f32;
        let mut finite = true;
        let mut done = 0;
        while done < total {
            let n = BLOCK.min(total - done);
            let mut l: Vec<f32> = (0..n)
                .map(|i| {
                    let t = done + i;
                    if t < burst {
                        (0.8 * (std::f64::consts::TAU * 1000.0 * t as f64 / SAMPLE_RATE).sin())
                            as f32
                    } else {
                        0.0
                    }
                })
                .collect();
            let mut r = l.clone();
            plugin.process(&mut [&mut l, &mut r]);
            finite &= l.iter().chain(r.iter()).all(|s| s.is_finite());
            peak = peak.max(l.iter().fold(0.0, |m, s| m.max(s.abs())));
            if done >= burst * 4 {
                tail_energy += l.iter().map(|s| (s * s) as f64).sum::<f64>();
            }
            done += n;
        }
        (peak, (tail_energy / total as f64).sqrt() as f32, finite)
    };
    let (peak, tail_rms, finite) = render(plugin);
    println!("burst test: peak {peak:.4}, tail RMS {tail_rms:.6}, finite {finite}");
    println!(
        "  reverb tail audible: {}",
        if tail_rms > 1e-5 { "yes" } else { "NO" }
    );
    assert!(finite, "NaN or inf in output");

    match plugin.control().save_state() {
        Ok(state) => {
            println!("state: {} bytes", state.len());
            let restored = plugin.control().load_state(&state);
            println!("state restore: {restored:?}");
            let again = plugin.control().save_state().map(|s| s.len());
            println!("state after restore: {again:?}");
            let (_, tail2, finite2) = render(plugin);
            println!("after restore: tail RMS {tail2:.6}, finite {finite2}");
        }
        Err(e) => println!("state: unavailable ({e})"),
    }
}

#[cfg(windows)]
fn run_editor(plugin: &mut PluginInstance, name: &str, format: PluginFormat, secs: f64) {
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };

    println!("has_editor: {}", plugin.has_editor());
    let title = format!("Ovra probe editor {} {name}", format.extension());
    if let Err(e) = plugin.open_editor(&title) {
        println!("open_editor failed: {e}");
        return;
    }
    println!(
        "editor open: {} (window title {title:?})",
        plugin.editor_is_open()
    );
    // Opening twice must only raise the window.
    plugin.open_editor(&title).expect("reopen while open");

    let start = Instant::now();
    let mut blocks = 0u64;
    while start.elapsed() < Duration::from_secs_f64(secs) && plugin.editor_is_open() {
        // SAFETY: standard message pump on the thread that owns the window.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        plugin.idle();
        let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
        plugin.process(&mut [&mut l, &mut r]);
        blocks += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    plugin.idle();
    let by_user = !plugin.editor_is_open() && start.elapsed() < Duration::from_secs_f64(secs);
    println!(
        "pumped {blocks} blocks; {}",
        if by_user {
            "editor was closed by the user"
        } else {
            "time is up"
        }
    );
    plugin.close_editor();
    println!("editor open after close: {}", plugin.editor_is_open());
    // Reopen and close once more to prove the cycle is repeatable.
    plugin.open_editor(&title).expect("reopen after close");
    plugin.idle();
    plugin.close_editor();
    println!("reopen/close cycle ok");
}

#[cfg(not(windows))]
fn run_editor(_plugin: &mut PluginInstance, _name: &str, _format: PluginFormat, _secs: f64) {
    println!("editors are not supported on this platform");
}
