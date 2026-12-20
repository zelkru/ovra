//! Variable-ratio stereo resampler for device clock bridging.
//!
//! A polyphase windowed-sinc interpolator with a continuously adjustable
//! ratio. It converts between nominal sample rates (44.1 kHz to 48 kHz) and
//! absorbs the slow drift between independent device clocks, steered by a
//! fill-level controller in the engine.
//!
//! Design:
//! * 64 taps, 512 phases, linear interpolation between adjacent phases.
//! * Blackman-Harris window. Cutoff scales with the conversion ratio when
//!   downsampling so the output is free of aliasing.
//! * Fixed group delay of 32 input samples (0.67 ms at 48 kHz).
//! * `process` never allocates; the table is built once at construction.

use core::f64::consts::PI;

/// Filter length in input samples.
pub const TAPS: usize = 64;
const HALF: usize = TAPS / 2;
const PHASES: usize = 512;

/// Fractional resampler for two channels.
#[derive(Debug, Clone)]
pub struct StereoResampler {
    /// `(PHASES + 1) * TAPS` coefficients; row `p` is the kernel for a
    /// fractional position of `p / PHASES`.
    table: Vec<f32>,
    /// History per channel, stored twice so any window of `TAPS` samples is
    /// contiguous (`hist[w..w + TAPS]`).
    hist: [[f32; TAPS * 2]; 2],
    write: usize,
    /// Fractional position between `hist[HALF - 1]` and `hist[HALF]`, in [0, 1).
    pos: f64,
    base_step: f64,
    step: f64,
}

fn blackman_harris(x: f64) -> f64 {
    // x in [0, 1]
    let a = [0.358_75, 0.488_29, 0.141_28, 0.011_68];
    let t = 2.0 * PI * x;
    a[0] - a[1] * t.cos() + a[2] * (2.0 * t).cos() - a[3] * (3.0 * t).cos()
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

impl StereoResampler {
    /// Creates a resampler converting `source_rate` to `target_rate`.
    pub fn new(source_rate: f64, target_rate: f64) -> Self {
        let base_step = source_rate / target_rate;
        // When downsampling, lower the cutoff below the new Nyquist. A small
        // guard band keeps the transition region out of the audible top end.
        let cutoff = (1.0 / base_step).min(1.0) * 0.92;
        let mut table = vec![0.0_f32; (PHASES + 1) * TAPS];
        for p in 0..=PHASES {
            let frac = p as f64 / PHASES as f64;
            let row = &mut table[p * TAPS..(p + 1) * TAPS];
            let mut sum = 0.0;
            let mut tmp = [0.0_f64; TAPS];
            for (k, c) in tmp.iter_mut().enumerate() {
                // Distance from the interpolation point to tap k.
                let x = k as f64 - (HALF as f64 - 1.0) - frac;
                let w = blackman_harris((x + HALF as f64) / TAPS as f64);
                *c = cutoff * sinc(cutoff * x) * w;
                sum += *c;
            }
            // Normalize for exact unity gain at DC on every phase.
            for (dst, c) in row.iter_mut().zip(tmp.iter()) {
                *dst = (c / sum) as f32;
            }
        }
        Self {
            table,
            hist: [[0.0; TAPS * 2]; 2],
            write: 0,
            pos: 0.0,
            base_step,
            step: base_step,
        }
    }

    /// Nominal input samples consumed per output sample.
    pub fn base_step(&self) -> f64 {
        self.base_step
    }

    /// Sets a relative ratio correction, for example `+0.0001` to consume
    /// input 100 ppm faster. Clamped to ±2%.
    pub fn set_correction(&mut self, correction: f64) {
        self.step = self.base_step * (1.0 + correction.clamp(-0.02, 0.02));
    }

    /// Clears history. Call after a discontinuity in the input.
    pub fn reset(&mut self) {
        self.hist = [[0.0; TAPS * 2]; 2];
        self.pos = 0.0;
    }

    #[inline]
    fn push(&mut self, l: f32, r: f32) {
        self.hist[0][self.write] = l;
        self.hist[0][self.write + TAPS] = l;
        self.hist[1][self.write] = r;
        self.hist[1][self.write + TAPS] = r;
        self.write = (self.write + 1) % TAPS;
    }

    #[inline]
    fn interpolate(&self) -> (f32, f32) {
        let fp = self.pos * PHASES as f64;
        let p = (fp as usize).min(PHASES - 1);
        let t = (fp - p as f64) as f32;
        let a = &self.table[p * TAPS..(p + 1) * TAPS];
        let b = &self.table[(p + 1) * TAPS..(p + 2) * TAPS];
        let hl = &self.hist[0][self.write..self.write + TAPS];
        let hr = &self.hist[1][self.write..self.write + TAPS];
        let (mut l, mut r) = (0.0_f32, 0.0_f32);
        for k in 0..TAPS {
            let c = a[k] + (b[k] - a[k]) * t;
            l += c * hl[k];
            r += c * hr[k];
        }
        (l, r)
    }

    /// Produces `out_l.len()` output frames, pulling input frames from
    /// `next` as needed. `next` returns `None` when no input is available;
    /// the resampler then holds silence. Returns the number of input frames
    /// that were requested but unavailable.
    pub fn process(
        &mut self,
        out_l: &mut [f32],
        out_r: &mut [f32],
        mut next: impl FnMut() -> Option<(f32, f32)>,
    ) -> usize {
        let mut missing = 0;
        for (ol, or) in out_l.iter_mut().zip(out_r.iter_mut()) {
            let (l, r) = self.interpolate();
            *ol = l;
            *or = r;
            self.pos += self.step;
            while self.pos >= 1.0 {
                self.pos -= 1.0;
                let (a, b) = next().unwrap_or_else(|| {
                    missing += 1;
                    (0.0, 0.0)
                });
                self.push(a, b);
            }
        }
        missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * PI * freq * i as f64 / rate).sin() as f32)
            .collect()
    }

    /// Error of `y` against a best-fit sine at `freq`, in dB relative to the
    /// signal. Fits amplitude and phase by least squares.
    fn residual_db(y: &[f32], freq: f64, rate: f64) -> f64 {
        let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (i, &v) in y.iter().enumerate() {
            let w = 2.0 * PI * freq * i as f64 / rate;
            let (s, c) = w.sin_cos();
            ss += s * s;
            sc += s * c;
            cc += c * c;
            ys += v as f64 * s;
            yc += v as f64 * c;
        }
        let det = ss * cc - sc * sc;
        let a = (ys * cc - yc * sc) / det;
        let b = (yc * ss - ys * sc) / det;
        let mut err = 0.0;
        let mut sig = 0.0;
        for (i, &v) in y.iter().enumerate() {
            let w = 2.0 * PI * freq * i as f64 / rate;
            let fit = a * w.sin() + b * w.cos();
            err += (v as f64 - fit).powi(2);
            sig += fit * fit;
        }
        10.0 * (err / sig).log10()
    }

    fn convert(input: &[f32], from: f64, to: f64, frames: usize) -> Vec<f32> {
        let mut rs = StereoResampler::new(from, to);
        let mut it = input.iter();
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        rs.process(&mut l, &mut r, || it.next().map(|&s| (s, s)));
        l
    }

    #[test]
    fn unity_ratio_is_a_pure_delay() {
        let x = sine(1_000.0, 48_000.0, 4_000);
        let y = convert(&x, 48_000.0, 48_000.0, 3_000);
        // Fixed group delay of HALF input samples, plus one for the pull order.
        let d = HALF + 1;
        for i in 100..2_000 {
            assert!((y[i + d] - x[i]).abs() < 1e-3, "sample {i}");
        }
    }

    #[test]
    fn converts_44k1_to_48k_cleanly() {
        let x = sine(1_000.0, 44_100.0, 44_100);
        let y = convert(&x, 44_100.0, 48_000.0, 40_000);
        let db = residual_db(&y[1_000..39_000], 1_000.0, 48_000.0);
        assert!(db < -80.0, "residual {db:.1} dB");
    }

    #[test]
    fn converts_48k_to_44k1_cleanly() {
        let x = sine(5_000.0, 48_000.0, 48_000);
        let y = convert(&x, 48_000.0, 44_100.0, 40_000);
        let db = residual_db(&y[1_000..39_000], 5_000.0, 44_100.0);
        assert!(db < -70.0, "residual {db:.1} dB");
    }

    #[test]
    fn suppresses_aliasing_when_downsampling() {
        // 23 kHz is above the 22.05 kHz output Nyquist and must be removed.
        let x = sine(23_000.0, 48_000.0, 48_000);
        let y = convert(&x, 48_000.0, 44_100.0, 40_000);
        let rms = (y[1_000..].iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
        assert!(rms < 0.01, "alias rms {rms}");
    }

    #[test]
    fn dc_has_unity_gain() {
        let x = vec![0.5_f32; 2_000];
        let y = convert(&x, 44_100.0, 48_000.0, 1_500);
        assert!((y[1_000] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn reports_missing_input() {
        let mut rs = StereoResampler::new(48_000.0, 48_000.0);
        let mut l = [0.0; 64];
        let mut r = [0.0; 64];
        assert_eq!(rs.process(&mut l, &mut r, || None), 64);
    }
}
