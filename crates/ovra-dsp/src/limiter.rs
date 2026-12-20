//! True-peak lookahead limiter.
//!
//! Signal path: the input is delayed by the lookahead and multiplied by a
//! smooth gain computed ahead of time from the undelayed signal.
//!
//! Gain computation, per input frame:
//!
//! 1. A 4x oversampled true-peak estimate of the newest frame: a 16-tap
//!    polyphase windowed-sinc interpolator yields three inter-sample points
//!    (at 1/4, 2/4, 3/4) in addition to the sample itself, taken across all
//!    channels (stereo-linked). The estimate lags the newest input by
//!    `TP_DELAY` samples.
//! 2. The required gain `ceiling / peak` is passed through a sliding-window
//!    minimum of `W` frames.
//! 3. An attack-instant, one-pole-release envelope follows that minimum, so
//!    the envelope never exceeds it.
//! 4. A boxcar average of `W` frames turns the envelope's steps into linear
//!    ramps. Because the average of values that are each at most `r` is at
//!    most `r`, the gain reaches the required value exactly when the peak
//!    leaves the delay line.
//!
//! Total latency equals the lookahead (`round(1.5 ms * rate)` samples). All
//! buffers are sized at construction for the maximum sample rate.

use crate::level::{db_to_gain, gain_to_db};
use core::f64::consts::PI;

/// Maximum supported sample rate in Hz.
pub const MAX_SAMPLE_RATE: f32 = 192_000.0;
/// Lookahead in milliseconds.
pub const LOOKAHEAD_MS: f32 = 1.5;

const TAPS: usize = 16;
/// Delay of the true-peak estimate relative to the newest sample.
const TP_DELAY: usize = TAPS / 2;
const MAX_LOOKAHEAD: usize = (LOOKAHEAD_MS * 0.001 * MAX_SAMPLE_RATE) as usize + 1;
const MAX_WINDOW: usize = MAX_LOOKAHEAD - TP_DELAY + 1;

/// Limiter parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimiterParams {
    /// Output true-peak ceiling in dBFS.
    pub ceiling_db: f32,
    /// Time for the gain to recover, in milliseconds.
    pub release_ms: f32,
}

impl Default for LimiterParams {
    fn default() -> Self {
        Self {
            ceiling_db: -1.0,
            release_ms: 80.0,
        }
    }
}

/// Polyphase interpolation taps for the three inter-sample phases.
fn interpolation_table() -> [[f32; TAPS]; 3] {
    let mut table = [[0.0_f32; TAPS]; 3];
    for (p, row) in table.iter_mut().enumerate() {
        let f = (p + 1) as f64 * 0.25;
        let mut taps = [0.0_f64; TAPS];
        for (j, t) in taps.iter_mut().enumerate() {
            let d = (TP_DELAY - 1) as f64 + f - j as f64;
            let sinc = if d.abs() < 1e-12 {
                1.0
            } else {
                (PI * d).sin() / (PI * d)
            };
            let window = 0.5 * (1.0 + (PI * d / TP_DELAY as f64).cos());
            *t = sinc * window;
        }
        let sum: f64 = taps.iter().sum();
        for (r, t) in row.iter_mut().zip(taps) {
            *r = (t / sum) as f32;
        }
    }
    table
}

/// A true-peak lookahead limiter for `C` channels.
#[derive(Debug, Clone)]
pub struct Limiter<const C: usize> {
    params: LimiterParams,
    sample_rate: f32,
    ceiling: f32,
    release: f32,
    table: [[f32; TAPS]; 3],
    /// Detector history, double-buffered for contiguous windows.
    hist: [[f32; TAPS * 2]; C],
    hist_pos: usize,
    /// Audio delay line (length `latency`).
    delay: [Vec<f32>; C],
    delay_pos: usize,
    latency: usize,
    window: usize,
    // Sliding-window minimum (monotonic deque in a ring).
    min_idx: Vec<u64>,
    min_val: Vec<f32>,
    min_head: usize,
    min_len: usize,
    counter: u64,
    // Release envelope and boxcar smoother.
    envelope: f32,
    box_ring: Vec<f32>,
    box_pos: usize,
    box_sum: f64,
    gain: f32,
}

impl<const C: usize> Limiter<C> {
    /// Creates a limiter. `sample_rate` is clamped to [`MAX_SAMPLE_RATE`].
    pub fn new(sample_rate: f32, params: LimiterParams) -> Self {
        let sample_rate = sample_rate.clamp(8_000.0, MAX_SAMPLE_RATE);
        let latency = ((LOOKAHEAD_MS * 0.001 * sample_rate).round() as usize).max(TP_DELAY + 1);
        let window = latency - TP_DELAY + 1;
        let mut l = Self {
            params,
            sample_rate,
            ceiling: 1.0,
            release: 0.0,
            table: interpolation_table(),
            hist: [[0.0; TAPS * 2]; C],
            hist_pos: 0,
            delay: core::array::from_fn(|_| vec![0.0; MAX_LOOKAHEAD]),
            delay_pos: 0,
            latency,
            window,
            min_idx: vec![0; MAX_WINDOW + 1],
            min_val: vec![1.0; MAX_WINDOW + 1],
            min_head: 0,
            min_len: 0,
            counter: 0,
            envelope: 1.0,
            box_ring: vec![1.0; MAX_WINDOW],
            box_pos: 0,
            box_sum: window as f64,
            gain: 1.0,
        };
        l.set_params(params);
        l
    }

    /// Applies new parameters without disturbing running state.
    pub fn set_params(&mut self, p: LimiterParams) {
        self.params = p;
        self.ceiling = db_to_gain(p.ceiling_db.min(0.0));
        self.release = crate::dynamics::time_coeff(self.sample_rate, p.release_ms);
    }

    pub fn params(&self) -> &LimiterParams {
        &self.params
    }

    /// Processing latency in samples (the lookahead).
    pub fn latency_samples(&self) -> usize {
        self.latency
    }

    /// Current gain reduction in dB (<= 0). For metering.
    pub fn reduction_db(&self) -> f32 {
        gain_to_db(self.gain)
    }

    /// Clears all state.
    pub fn reset(&mut self) {
        self.hist = [[0.0; TAPS * 2]; C];
        for d in self.delay.iter_mut() {
            d.fill(0.0);
        }
        self.delay_pos = 0;
        self.min_head = 0;
        self.min_len = 0;
        self.counter = 0;
        self.envelope = 1.0;
        self.box_ring.fill(1.0);
        self.box_pos = 0;
        self.box_sum = self.window as f64;
        self.gain = 1.0;
    }

    /// Pushes the sample into the detector history and returns the largest
    /// absolute value among the sample-rate point and the three inter-sample
    /// points of the delayed estimate window.
    #[inline]
    fn true_peak(&self, ch: usize) -> f32 {
        let w = &self.hist[ch][self.hist_pos..self.hist_pos + TAPS];
        let mut peak = w[TP_DELAY - 1].abs();
        for row in self.table.iter() {
            let mut acc = 0.0_f32;
            for k in 0..TAPS {
                acc += row[k] * w[k];
            }
            peak = peak.max(acc.abs());
        }
        peak
    }

    /// Limits planar channel buffers in place. Output is delayed by
    /// [`latency_samples`](Self::latency_samples).
    pub fn process(&mut self, channels: &mut [&mut [f32]; C]) {
        let frames = channels.first().map_or(0, |c| c.len());
        let cap = self.min_idx.len();
        let window = self.window;
        for i in 0..frames {
            // 1. Detector history and true-peak estimate (stereo-linked).
            for (ch, buf) in channels.iter().enumerate() {
                let x = buf[i];
                self.hist[ch][self.hist_pos] = x;
                self.hist[ch][self.hist_pos + TAPS] = x;
            }
            self.hist_pos = (self.hist_pos + 1) % TAPS;
            let mut peak = 0.0_f32;
            for ch in 0..C {
                peak = peak.max(self.true_peak(ch));
            }
            let required = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };

            // 2. Sliding-window minimum over the last `window` requirements.
            while self.min_len > 0 {
                let back = (self.min_head + self.min_len - 1) % cap;
                if self.min_val[back] >= required {
                    self.min_len -= 1;
                } else {
                    break;
                }
            }
            let slot = (self.min_head + self.min_len) % cap;
            self.min_idx[slot] = self.counter;
            self.min_val[slot] = required;
            self.min_len += 1;
            while self.min_idx[self.min_head] + window as u64 <= self.counter {
                self.min_head = (self.min_head + 1) % cap;
                self.min_len -= 1;
            }
            let windowed = self.min_val[self.min_head];
            self.counter += 1;

            // 3. Instant attack, one-pole release.
            self.envelope = if windowed < self.envelope {
                windowed
            } else {
                self.envelope + (windowed - self.envelope) * (1.0 - self.release)
            };

            // 4. Boxcar smoothing turns steps into ramps.
            self.box_sum += (self.envelope - self.box_ring[self.box_pos]) as f64;
            self.box_ring[self.box_pos] = self.envelope;
            self.box_pos = (self.box_pos + 1) % window;
            self.gain = ((self.box_sum / window as f64) as f32).min(1.0);

            // 5. Delay the audio and apply the gain.
            let ceiling = self.ceiling;
            for (buf, line) in channels.iter_mut().zip(self.delay.iter_mut()) {
                let delayed = line[self.delay_pos];
                line[self.delay_pos] = buf[i];
                buf[i] = (delayed * self.gain).clamp(-ceiling, ceiling);
            }
            self.delay_pos += 1;
            if self.delay_pos == self.latency {
                self.delay_pos = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(freq: f64, amp: f32, phase: f64, n: usize, rate: f32) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * PI * freq * i as f64 / rate as f64 + phase).sin() as f32)
            .collect()
    }

    /// Reference true peak: 8x oversampling with a long windowed sinc.
    fn reference_true_peak(x: &[f32]) -> f32 {
        const HALF: isize = 32;
        let mut peak = 0.0_f32;
        for n in (HALF as usize)..(x.len() - HALF as usize) {
            for p in 0..8 {
                let f = p as f64 / 8.0;
                let mut acc = 0.0_f64;
                for k in -(HALF - 1)..=HALF {
                    let d = f - k as f64;
                    let s = if d.abs() < 1e-12 {
                        1.0
                    } else {
                        (PI * d).sin() / (PI * d)
                    };
                    let w = 0.5 * (1.0 + (PI * d / HALF as f64).cos());
                    acc += x[(n as isize + k) as usize] as f64 * s * w;
                }
                peak = peak.max(acc.abs() as f32);
            }
        }
        peak
    }

    #[test]
    fn latency_is_lookahead() {
        let l = Limiter::<2>::new(48_000.0, LimiterParams::default());
        assert_eq!(l.latency_samples(), 72);
        let l = Limiter::<2>::new(192_000.0, LimiterParams::default());
        assert_eq!(l.latency_samples(), 288);
    }

    #[test]
    fn loud_sine_never_exceeds_ceiling() {
        let mut lim = Limiter::<2>::new(SR, LimiterParams::default());
        let ceiling = db_to_gain(-1.0);
        let mut l = sine(997.0, 2.0, 0.0, 48_000, SR); // +6 dBFS
        let mut r = l.clone();
        lim.process(&mut [&mut l, &mut r]);
        let warm = lim.latency_samples() * 4;
        let peak = l[warm..].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
        assert!(peak <= ceiling, "peak {peak} > {ceiling}");
        // And it is not over-limiting: within 0.6 dB of the ceiling.
        assert!(peak > ceiling * 0.93, "peak {peak}");
        assert_eq!(l, r);
    }

    #[test]
    fn inter_sample_peaks_stay_under_ceiling() {
        // A sine at fs/4 with 45 degree phase: sample peak is 0.707 of the
        // true peak, so only a true-peak detector holds the ceiling.
        let mut lim = Limiter::<1>::new(SR, LimiterParams::default());
        let ceiling = db_to_gain(-1.0);
        let mut x = sine(12_000.0, 1.5, PI / 4.0, 24_000, SR);
        lim.process(&mut [&mut x]);
        let steady = &x[12_000..];
        let true_peak = reference_true_peak(steady);
        assert!(
            true_peak <= ceiling * 1.012,
            "true peak {} dBFS",
            gain_to_db(true_peak)
        );
    }

    #[test]
    fn transient_on_quiet_signal_is_caught() {
        let mut lim = Limiter::<1>::new(SR, LimiterParams::default());
        let ceiling = db_to_gain(-1.0);
        let mut x = sine(440.0, 0.1, 0.0, 24_000, SR);
        for v in x[10_000..10_010].iter_mut() {
            *v = 3.0;
        }
        lim.process(&mut [&mut x]);
        assert!(x.iter().all(|v| v.abs() <= ceiling));
    }

    #[test]
    fn quiet_signal_is_only_delayed() {
        let mut lim = Limiter::<2>::new(SR, LimiterParams::default());
        let input = sine(1_000.0, 0.25, 0.0, 4_800, SR);
        let mut l = input.clone();
        let mut r = input.clone();
        lim.process(&mut [&mut l, &mut r]);
        let d = lim.latency_samples();
        assert!(l[..d].iter().all(|&v| v == 0.0));
        assert_eq!(&l[d..], &input[..input.len() - d]);
        assert_eq!(lim.reduction_db(), 0.0);
    }

    #[test]
    fn gain_recovers_after_burst() {
        let mut lim = Limiter::<1>::new(
            SR,
            LimiterParams {
                ceiling_db: -1.0,
                release_ms: 20.0,
            },
        );
        let mut x = vec![2.0_f32; 2_400];
        lim.process(&mut [&mut x]);
        assert!(lim.reduction_db() < -5.0);
        let mut quiet = vec![0.1_f32; 9_600];
        lim.process(&mut [&mut quiet]);
        assert!(lim.reduction_db() > -0.01, "{}", lim.reduction_db());
    }

    #[test]
    fn block_size_does_not_change_output() {
        let input = sine(500.0, 1.8, 0.3, 4_000, SR);
        let mut a = Limiter::<1>::new(SR, LimiterParams::default());
        let mut whole = input.clone();
        a.process(&mut [&mut whole]);
        let mut b = Limiter::<1>::new(SR, LimiterParams::default());
        let mut pieces = Vec::new();
        for c in input.chunks(37) {
            let mut v = c.to_vec();
            b.process(&mut [&mut v]);
            pieces.extend(v);
        }
        assert_eq!(whole, pieces);
    }
}
