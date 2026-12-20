//! Lists devices with engine periods and plays SILENCE through one output to
//! measure the negotiated period and ca[--mode shared|ll|excl] [--period N]back cadence.
//!
//! ```text
//! cargo run -p ovra-backend --example probe --release -- \
//!     [--cpal] [--list-only] [--mode shared|ll|excl] [--device <substring>] [--secs N]
//! ```

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ovra_backend::{
    cpal_backend, default_backend, find_device, BackendExt, Direction, ShareMode, StreamConfig,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |n: &str| args.iter().any(|a| a == n);
    let value = |n: &str| {
        args.iter()
            .position(|a| a == n)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };

    #[cfg(windows)]
    if flag("--timer-1ms") {
        // SAFETY: plain winmm call; paired with no end call because the process exits.
        unsafe { windows::Win32::Media::timeBeginPeriod(1) };
    }
    let backend = if flag("--cpal") {
        cpal_backend()
    } else {
        default_backend()
    };
    println!("backend: {}", backend.kind());

    let devices = match backend.devices() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("enumeration failed: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "{:<6} {:<3} {:<48} {:>3} {:>6} {:>12} {:>10}",
        "dir", "def", "name", "ch", "rate", "shared min/def", "excl min"
    );
    let fmt = |v: Option<u32>| v.map_or("-".to_string(), |x| x.to_string());
    for d in &devices {
        println!(
            "{:<6} {:<3} {:<48} {:>3} {:>6} {:>6}/{:<6} {:>10}",
            format!("{:?}", d.direction),
            if d.is_default { "*" } else { "" },
            d.name.chars().take(48).collect::<String>(),
            d.channels,
            d.default_sample_rate,
            fmt(d.min_period_frames),
            fmt(d.default_period_frames),
            fmt(d.exclusive_min_period_frames),
        );
    }
    if flag("--list-only") {
        return;
    }

    if let Some(q) = value("--input") {
        capture_probe(
            backend.as_ref(),
            &devices,
            Capture::Device(q),
            value("--secs"),
        );
        return;
    }
    if let Some(pid) = value("--loopback") {
        let pid: u32 = pid.parse().expect("pid");
        capture_probe(
            backend.as_ref(),
            &devices,
            Capture::Process(pid),
            value("--secs"),
        );
        return;
    }

    let mode = match value("--mode").as_deref() {
        Some("shared") => ShareMode::Shared,
        Some("excl") => ShareMode::Exclusive,
        _ => ShareMode::SharedLowLatency,
    };
    let secs: u64 = value("--secs").and_then(|s| s.parse().ok()).unwrap_or(2);
    let device = value("--device").map(|q| {
        find_device(&devices, Direction::Output, &q)
            .unwrap_or_else(|| {
                eprintln!("no output device matches {q:?}");
                std::process::exit(1);
            })
            .clone()
    });
    let rate = device.as_ref().map_or(48_000, |d| d.default_sample_rate);
    let channels = device.as_ref().map_or(2, |d| d.channels);
    let config = StreamConfig {
        sample_rate: rate,
        channels,
        period_frames: value("--period").and_then(|s| s.parse().ok()),
        mode,
    };

    let count = Arc::new(AtomicU64::new(0));
    let last = Arc::new(Mutex::new(None::<Instant>));
    // Intervals in microseconds: sum, max, and sum of squares for the deviation.
    let sum_us = Arc::new(AtomicU64::new(0));
    let max_us = Arc::new(AtomicU64::new(0));
    let frames_total = Arc::new(AtomicU64::new(0));
    let (c, l, s, m, f) = (
        count.clone(),
        last.clone(),
        sum_us.clone(),
        max_us.clone(),
        frames_total.clone(),
    );

    let target = device.as_ref().map(|d| d.id.clone());
    println!(
        "\nopening {:?} output: {} ({} Hz, {} ch), requested mode {:?}",
        backend.kind(),
        device
            .as_ref()
            .map_or("system default", |d| d.name.as_str()),
        rate,
        channels,
        mode
    );
    let stream = backend.open_output(target.as_ref(), config, move |buf, info| {
        buf.fill(0.0); // silence, never audible
        let now = Instant::now();
        if let Ok(mut g) = l.try_lock() {
            if let Some(prev) = g.replace(now) {
                let us = now.duration_since(prev).as_micros() as u64;
                s.fetch_add(us, Ordering::Relaxed);
                m.fetch_max(us, Ordering::Relaxed);
            }
        }
        f.fetch_add(
            (buf.len() / info.channels as usize) as u64,
            Ordering::Relaxed,
        );
        c.fetch_add(1, Ordering::Relaxed);
    });
    let stream = match stream {
        Ok(s) => s,
        Err(e) => {
            println!("FAILED to open: {e}");
            std::process::exit(2);
        }
    };
    let info = stream.info();
    println!(
        "negotiated: mode={:?} fell_back={} rate={} ch={} period={} frames ({:.2} ms) buffer={} latency={} frames ({:.2} ms)",
        info.mode,
        info.fell_back,
        info.sample_rate,
        info.channels,
        info.period_frames,
        info.period_ms(),
        info.buffer_frames,
        info.latency_frames,
        info.latency_frames as f64 * 1000.0 / info.sample_rate as f64
    );
    std::thread::sleep(Duration::from_secs(secs));
    if let Some(e) = stream.try_error() {
        println!("stream error: {e}");
    }
    drop(stream);

    let n = count.load(Ordering::Relaxed);
    let intervals = n.saturating_sub(1).max(1);
    println!(
        "callbacks: {n}, mean interval: {:.3} ms, max interval: {:.3} ms, mean frames/callback: {:.1}",
        sum_us.load(Ordering::Relaxed) as f64 / intervals as f64 / 1000.0,
        max_us.load(Ordering::Relaxed) as f64 / 1000.0,
        frames_total.load(Ordering::Relaxed) as f64 / n.max(1) as f64
    );
}

enum Capture {
    Device(String),
    Process(u32),
}

/// Opens a capture stream (device or process loopback) and prints the cadence
/// and peak level only; no audio is stored or played.
fn capture_probe(
    backend: &dyn ovra_backend::Backend,
    devices: &[ovra_backend::DeviceInfo],
    what: Capture,
    secs: Option<String>,
) {
    let secs: u64 = secs.and_then(|s| s.parse().ok()).unwrap_or(2);
    let calls = Arc::new(AtomicU64::new(0));
    let frames = Arc::new(AtomicU64::new(0));
    let peak = Arc::new(AtomicU64::new(0));
    let (c, f, p) = (calls.clone(), frames.clone(), peak.clone());
    let cb = move |buf: &mut [f32], info: ovra_backend::StreamInfo| {
        c.fetch_add(1, Ordering::Relaxed);
        f.fetch_add(
            (buf.len() / info.channels as usize) as u64,
            Ordering::Relaxed,
        );
        let pk = buf.iter().fold(0.0f32, |a, x| a.max(x.abs()));
        p.fetch_max((pk * 1_000_000.0) as u64, Ordering::Relaxed);
    };
    let config = StreamConfig {
        sample_rate: 48_000,
        channels: 2,
        period_frames: None,
        mode: ShareMode::SharedLowLatency,
    };
    let stream = match what {
        Capture::Device(q) => {
            let d = find_device(devices, Direction::Input, &q).expect("no matching input");
            let config = StreamConfig {
                sample_rate: d.default_sample_rate,
                channels: d.channels,
                ..config
            };
            println!("capture from {}", d.name);
            backend.open_input_boxed(Some(&d.id), config, Box::new(cb))
        }
        Capture::Process(pid) => {
            println!("process loopback of pid {pid} (tree)");
            backend.open_process_loopback_boxed(pid, true, config, Box::new(cb))
        }
    };
    let stream = match stream {
        Ok(s) => s,
        Err(e) => {
            println!("FAILED to open: {e}");
            return;
        }
    };
    println!("negotiated: {:?}", stream.info());
    std::thread::sleep(Duration::from_secs(secs));
    drop(stream);
    println!(
        "callbacks: {}, frames: {}, peak: {:.4}",
        calls.load(Ordering::Relaxed),
        frames.load(Ordering::Relaxed),
        peak.load(Ordering::Relaxed) as f64 / 1e6
    );
}
