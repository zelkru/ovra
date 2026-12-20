//! `ovra latency`: round-trip audio latency measurement through a loopback.
//!
//! A log-sine sweep is played on an output device while an input device
//! records. The delay between the two is found by cross-correlation (FFT based)
//! and refined with parabolic interpolation. The signal processing lives in
//! pure functions ([`sweep`], [`estimate_delay`]) so it is testable without
//! hardware.

use std::f64::consts::PI;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SizedSample, StreamInstant};

/// Sweep duration in seconds.
const SWEEP_SECS: f64 = 0.1;
/// Silence before the sweep in the playback buffer, in seconds.
const LEAD_SECS: f64 = 0.3;
/// Recording length in seconds.
const RECORD_SECS: f64 = 1.5;
/// Lowest and highest sweep frequency, as a fraction of the sample rate / in Hz.
const F_LOW_HZ: f64 = 200.0;
const F_HIGH_FRAC: f64 = 0.4;
/// Peak-to-sidelobe ratio below which a run is rejected.
const MIN_PSR: f32 = 4.0;
/// Output amplitude of the sweep (linear).
const AMPLITUDE: f32 = 0.5;

/// Result of a delay estimation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayEstimate {
    /// Delay of the reference inside the recording, in samples (fractional).
    pub delay: f64,
    /// Correlation peak divided by the largest value outside the main lobe.
    pub psr: f32,
}

/// Value of the log sweep at fractional sample position `t` (in samples).
/// Zero outside `[0, n)`. Edges are faded with a raised cosine.
pub fn sweep_at(t: f64, n: usize, rate: f64) -> f32 {
    let len = n as f64;
    if t < 0.0 || t >= len {
        return 0.0;
    }
    let dur = len / rate;
    let f0 = F_LOW_HZ;
    let f1 = F_HIGH_FRAC * rate;
    let k = f1 / f0;
    let secs = t / rate;
    let phase = 2.0 * PI * f0 * dur / k.ln() * (k.powf(secs / dur) - 1.0);
    let fade = (0.015 * rate).min(len / 4.0);
    let env = if t < fade {
        0.5 - 0.5 * (PI * t / fade).cos()
    } else if t > len - fade {
        0.5 - 0.5 * (PI * (len - t) / fade).cos()
    } else {
        1.0
    };
    (phase.sin() * env) as f32
}

/// The reference sweep for a sample rate.
pub fn sweep(rate: u32) -> Vec<f32> {
    let n = (SWEEP_SECS * rate as f64).round() as usize;
    (0..n).map(|i| sweep_at(i as f64, n, rate as f64)).collect()
}

fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    debug_assert!(n.is_power_of_two());
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = 2.0 * PI / len as f64 * if inverse { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
    if inverse {
        let s = 1.0 / n as f64;
        re.iter_mut().for_each(|v| *v *= s);
        im.iter_mut().for_each(|v| *v *= s);
    }
}

/// Estimates where `reference` occurs inside `recorded` (cross-correlation,
/// parabolic peak refinement). Returns `None` when inputs are too short, silent,
/// or the peak sits at the edge of the search range.
pub fn estimate_delay(reference: &[f32], recorded: &[f32]) -> Option<DelayEstimate> {
    if reference.len() < 8 || recorded.len() < reference.len() + 2 {
        return None;
    }
    let size = (recorded.len() + reference.len()).next_power_of_two();
    let (mut ar, mut ai) = (vec![0.0; size], vec![0.0; size]);
    let (mut br, mut bi) = (vec![0.0; size], vec![0.0; size]);
    for (d, s) in ar.iter_mut().zip(recorded) {
        *d = f64::from(*s);
    }
    for (d, s) in br.iter_mut().zip(reference) {
        *d = f64::from(*s);
    }
    fft(&mut ar, &mut ai, false);
    fft(&mut br, &mut bi, false);
    // corr = IFFT(R * conj(F))
    for i in 0..size {
        let (r, m) = (ar[i], ai[i]);
        let (fr, fi) = (br[i], -bi[i]);
        ar[i] = r * fr - m * fi;
        ai[i] = r * fi + m * fr;
    }
    fft(&mut ar, &mut ai, true);

    let max_lag = recorded.len() - reference.len();
    let corr: Vec<f64> = (0..=max_lag).map(|k| ar[k].abs()).collect();
    let (peak_i, &peak) = corr.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    if peak <= 1e-9 || peak_i == 0 || peak_i == max_lag {
        return None;
    }
    let excl = (reference.len() / 100).max(32);
    let side = corr
        .iter()
        .enumerate()
        .filter(|(i, _)| i.abs_diff(peak_i) > excl)
        .map(|(_, v)| *v)
        .fold(0.0, f64::max);
    let psr = if side > 0.0 {
        peak / side
    } else {
        f64::INFINITY
    };

    let (y0, y1, y2) = (corr[peak_i - 1], corr[peak_i], corr[peak_i + 1]);
    let denom = y0 - 2.0 * y1 + y2;
    let off = if denom.abs() > 1e-12 {
        (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(DelayEstimate {
        delay: peak_i as f64 + off,
        psr: psr as f32,
    })
}

/// Median of a non-empty slice.
fn median(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

fn name_of(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unnamed device>".into())
}

/// Exact (case-insensitive) match wins over substring match.
fn find(devices: impl Iterator<Item = cpal::Device>, query: &str) -> Result<cpal::Device> {
    let q = query.to_lowercase();
    let mut partial = None;
    for d in devices {
        let n = name_of(&d).to_lowercase();
        if n == q {
            return Ok(d);
        }
        if partial.is_none() && n.contains(&q) {
            partial = Some(d);
        }
    }
    partial.with_context(|| format!("no device matches \"{query}\""))
}

fn secs_between(later: StreamInstant, earlier: StreamInstant) -> f64 {
    match later.checked_duration_since(earlier) {
        Some(d) => d.as_secs_f64(),
        None => -earlier.duration_since(later).as_secs_f64(),
    }
}

/// One measurement: returns the round trip in seconds and the estimate.
struct Capture {
    samples: Vec<f32>,
    /// Capture instant of the first recorded frame.
    first: Option<StreamInstant>,
}

fn run_once(
    out_dev: &cpal::Device,
    in_dev: &cpal::Device,
    out_cfg: &cpal::SupportedStreamConfig,
    in_cfg: &cpal::SupportedStreamConfig,
    reference: &[f32],
    rate: u32,
) -> Result<(f64, DelayEstimate)> {
    let want = (RECORD_SECS * rate as f64) as usize;
    let capture = Arc::new(Mutex::new(Capture {
        samples: Vec::with_capacity(want),
        first: None,
    }));
    let done = Arc::new(AtomicBool::new(false));
    let failed = Arc::new(Mutex::new(None::<String>));

    let in_stream = build_input(in_dev, in_cfg, &capture, &done, want, &failed)?;
    in_stream.play().context("starting input stream")?;
    std::thread::sleep(Duration::from_millis(100));

    let lead = (LEAD_SECS * rate as f64) as u64;
    let emit = Arc::new(Mutex::new(None::<StreamInstant>));
    let out_stream = build_output(out_dev, out_cfg, reference, lead, rate, &emit, &failed)?;
    out_stream.play().context("starting output stream")?;

    let t0 = Instant::now();
    while !done.load(Ordering::Acquire) {
        if t0.elapsed() > Duration::from_secs(8) {
            bail!("timed out waiting for audio callbacks");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(out_stream);
    drop(in_stream);
    // Over/underrun reports are not fatal: a damaged run fails the quality check.
    if let Some(e) = failed.lock().unwrap().take() {
        eprintln!("    note: stream reported: {e}");
    }

    let cap = capture.lock().unwrap();
    let emit = emit
        .lock()
        .unwrap()
        .context("output never reached the sweep")?;
    let first = cap.first.context("no input data captured")?;
    let est = estimate_delay(reference, &cap.samples).context("no correlation peak found")?;
    // Time of the sweep arrival in the recording versus time it was played.
    let arrival = secs_between(first, emit) + est.delay / rate as f64;
    Ok((arrival, est))
}

fn build_input(
    dev: &cpal::Device,
    cfg: &cpal::SupportedStreamConfig,
    capture: &Arc<Mutex<Capture>>,
    done: &Arc<AtomicBool>,
    want: usize,
    failed: &Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream> {
    fn go<T: SizedSample + 'static>(
        dev: &cpal::Device,
        cfg: &cpal::SupportedStreamConfig,
        capture: &Arc<Mutex<Capture>>,
        done: &Arc<AtomicBool>,
        want: usize,
        failed: &Arc<Mutex<Option<String>>>,
    ) -> Result<cpal::Stream>
    where
        f32: FromSample<T>,
    {
        let ch = cfg.channels() as usize;
        let (capture, done, failed) = (capture.clone(), done.clone(), failed.clone());
        dev.build_input_stream(
            cfg.config(),
            move |data: &[T], info: &cpal::InputCallbackInfo| {
                let mut c = capture.lock().unwrap();
                if c.first.is_none() {
                    c.first = Some(info.timestamp().capture);
                }
                for frame in data.chunks(ch) {
                    if c.samples.len() < want {
                        c.samples.push(f32::from_sample(frame[0]));
                    }
                }
                if c.samples.len() >= want {
                    done.store(true, Ordering::Release);
                }
            },
            move |e| *failed.lock().unwrap() = Some(e.to_string()),
            None,
        )
        .context("building input stream")
    }
    match cfg.sample_format() {
        cpal::SampleFormat::F32 => go::<f32>(dev, cfg, capture, done, want, failed),
        cpal::SampleFormat::I16 => go::<i16>(dev, cfg, capture, done, want, failed),
        cpal::SampleFormat::I32 => go::<i32>(dev, cfg, capture, done, want, failed),
        f => bail!("unsupported input sample format {f:?}"),
    }
}

fn build_output(
    dev: &cpal::Device,
    cfg: &cpal::SupportedStreamConfig,
    reference: &[f32],
    lead: u64,
    rate: u32,
    emit: &Arc<Mutex<Option<StreamInstant>>>,
    failed: &Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream> {
    fn go<T: SizedSample + FromSample<f32> + 'static>(
        dev: &cpal::Device,
        cfg: &cpal::SupportedStreamConfig,
        reference: &[f32],
        lead: u64,
        rate: u32,
        emit: &Arc<Mutex<Option<StreamInstant>>>,
        failed: &Arc<Mutex<Option<String>>>,
    ) -> Result<cpal::Stream> {
        let ch = cfg.channels() as usize;
        let reference = reference.to_vec();
        let (emit, failed) = (emit.clone(), failed.clone());
        let pos = AtomicU64::new(0);
        dev.build_output_stream(
            cfg.config(),
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                let start = pos.load(Ordering::Relaxed);
                let frames = (data.len() / ch) as u64;
                if start <= lead && lead < start + frames {
                    let off = Duration::from_secs_f64((lead - start) as f64 / rate as f64);
                    *emit.lock().unwrap() = info.timestamp().playback.checked_add(off);
                }
                for (i, frame) in data.chunks_mut(ch).enumerate() {
                    let n = start + i as u64;
                    let v = if n >= lead {
                        reference.get((n - lead) as usize).copied().unwrap_or(0.0) * AMPLITUDE
                    } else {
                        0.0
                    };
                    frame.fill(T::from_sample(v));
                }
                pos.store(start + frames, Ordering::Relaxed);
            },
            move |e| *failed.lock().unwrap() = Some(e.to_string()),
            None,
        )
        .context("building output stream")
    }
    match cfg.sample_format() {
        cpal::SampleFormat::F32 => go::<f32>(dev, cfg, reference, lead, rate, emit, failed),
        cpal::SampleFormat::I16 => go::<i16>(dev, cfg, reference, lead, rate, emit, failed),
        cpal::SampleFormat::I32 => go::<i32>(dev, cfg, reference, lead, rate, emit, failed),
        f => bail!("unsupported output sample format {f:?}"),
    }
}

/// Entry point for `ovra latency`.
pub fn run(output: &str, input: &str, runs: usize, rate: Option<u32>) -> Result<()> {
    let host = cpal::default_host();
    let out_dev = find(host.output_devices()?, output).context("output device")?;
    let in_dev = find(host.input_devices()?, input).context("input device")?;
    let mut out_cfg = out_dev.default_output_config()?;
    let mut in_cfg = in_dev.default_input_config()?;
    if let Some(r) = rate {
        let pick = |ranges: Vec<cpal::SupportedStreamConfigRange>| {
            ranges
                .into_iter()
                .filter(|c| c.contains_rate(r))
                .min_by_key(|c| match c.sample_format() {
                    cpal::SampleFormat::F32 => 0,
                    cpal::SampleFormat::I16 => 1,
                    cpal::SampleFormat::I32 => 2,
                    _ => 3,
                })
                .map(|c| c.with_sample_rate(r))
        };
        out_cfg = pick(out_dev.supported_output_configs()?.collect())
            .with_context(|| format!("output device does not support {r} Hz"))?;
        in_cfg = pick(in_dev.supported_input_configs()?.collect())
            .with_context(|| format!("input device does not support {r} Hz"))?;
    }
    let (out_rate, in_rate) = (out_cfg.sample_rate(), in_cfg.sample_rate());
    if out_rate != in_rate {
        bail!(
            "sample rates differ (output {out_rate} Hz, input {in_rate} Hz): set both devices to the same rate or pass --rate"
        );
    }
    let rate = out_rate;
    println!("Output: {} ({rate} Hz)", name_of(&out_dev));
    println!("Input:  {} ({rate} Hz)", name_of(&in_dev));

    let reference = sweep(rate);
    let mut accepted = Vec::new();
    for run in 1..=runs {
        match run_once(&out_dev, &in_dev, &out_cfg, &in_cfg, &reference, rate) {
            Ok((secs, est)) if est.psr >= MIN_PSR && secs > 0.0 => {
                println!(
                    "  run {run}: {:7.2} ms ({:8.1} frames)  psr {:.1}",
                    secs * 1e3,
                    secs * rate as f64,
                    est.psr
                );
                accepted.push(secs);
            }
            Ok((secs, est)) => println!(
                "  run {run}: rejected ({:.2} ms, psr {:.1}, need {MIN_PSR}): signal too weak or noisy, is the loopback connected?",
                secs * 1e3,
                est.psr
            ),
            Err(e) => println!("  run {run}: failed: {e:#}"),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if accepted.is_empty() {
        bail!("no valid measurement");
    }
    let m = median(&accepted);
    println!(
        "Median round trip: {:.2} ms ({:.1} frames) from {}/{} valid runs",
        m * 1e3,
        m * rate as f64,
        accepted.len(),
        runs
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise in [-1, 1).
    fn noise(state: &mut u64) -> f32 {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*state >> 33) as f32 / (1u64 << 30) as f32) - 1.0
    }

    /// Recording with the sweep delayed by `delay` samples (fractional).
    fn make(rate: u32, delay: f64, gain: f32, noise_amp: f32, seed: u64) -> (Vec<f32>, Vec<f32>) {
        let reference = sweep(rate);
        let n = reference.len();
        let total = (1.0 * rate as f64) as usize;
        let mut st = seed;
        let rec = (0..total)
            .map(|i| gain * sweep_at(i as f64 - delay, n, rate as f64) + noise_amp * noise(&mut st))
            .collect();
        (reference, rec)
    }

    #[test]
    fn integer_delays_clean() {
        for d in [1000.0, 4321.0, 12000.0] {
            let (r, rec) = make(48_000, d, 0.3, 0.0, 1);
            let e = estimate_delay(&r, &rec).unwrap();
            assert!((e.delay - d).abs() < 0.1, "delay {d}: got {}", e.delay);
        }
    }

    #[test]
    fn fractional_delays_clean() {
        for d in [1000.25, 2345.5, 7777.8, 9000.1] {
            let (r, rec) = make(48_000, d, 0.5, 0.0, 1);
            let e = estimate_delay(&r, &rec).unwrap();
            assert!((e.delay - d).abs() < 0.1, "delay {d}: got {}", e.delay);
            assert!(e.psr > 6.0, "psr {}", e.psr);
        }
    }

    #[test]
    fn noisy_attenuated_copy() {
        for (i, d) in [1500.0, 3333.4, 8000.75].into_iter().enumerate() {
            // Signal RMS about 0.07, noise RMS about 0.06: roughly 1 dB SNR.
            let (r, rec) = make(44_100, d, 0.1, 0.1, 42 + i as u64);
            let e = estimate_delay(&r, &rec).unwrap();
            assert!((e.delay - d).abs() < 1.0, "delay {d}: got {}", e.delay);
        }
    }

    #[test]
    fn noise_only_has_low_quality() {
        let r = sweep(48_000);
        let mut st = 7;
        let rec: Vec<f32> = (0..48_000).map(|_| noise(&mut st)).collect();
        let e = estimate_delay(&r, &rec);
        assert!(e.is_none_or(|e| e.psr < MIN_PSR), "{e:?}");
    }

    #[test]
    fn silence_and_short_inputs_are_rejected() {
        let r = sweep(48_000);
        assert!(estimate_delay(&r, &vec![0.0; 48_000]).is_none());
        assert!(estimate_delay(&r, &r[..100]).is_none());
    }

    #[test]
    fn median_works() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
    }
}
