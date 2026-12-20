//! Second-order IIR filters (RBJ Audio EQ Cookbook) in transposed direct form II.

use core::f32::consts::PI;

use crate::flush_denormal;

/// Filter response shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKind {
    /// Peaking (bell) filter. Uses `gain_db` and `q`.
    #[default]
    Peak,
    /// Low shelf. Uses `gain_db` and `q` as shelf slope.
    LowShelf,
    /// High shelf. Uses `gain_db` and `q` as shelf slope.
    HighShelf,
    /// 12 dB/oct high-pass ("low cut").
    HighPass,
    /// 12 dB/oct low-pass ("high cut").
    LowPass,
    /// Band-pass with constant 0 dB peak gain.
    BandPass,
    /// Notch.
    Notch,
}

/// Normalized biquad coefficients (`a0 == 1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadCoefficients {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl BiquadCoefficients {
    /// Coefficients that pass the signal unchanged.
    pub const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    /// Designs a filter. Frequencies are clamped to a safe range below Nyquist.
    pub fn design(kind: FilterKind, sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Self {
        // Coefficients are computed in f64 so that low-frequency, high-Q
        // designs stay accurate at high sample rates.
        let sr = sample_rate as f64;
        let f = (freq as f64).clamp(10.0, sr * 0.49);
        let q = (q as f64).max(0.025);
        let a = 10.0_f64.powf(gain_db as f64 / 40.0);
        let w0 = 2.0 * PI as f64 * f / sr;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::Peak => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - k),
                    (a + 1.0) + (a - 1.0) * cos_w0 + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - k,
                )
            }
            FilterKind::HighShelf => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - k),
                    (a + 1.0) - (a - 1.0) * cos_w0 + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - k,
                )
            }
            FilterKind::HighPass => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::LowPass => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha),
            FilterKind::Notch => (
                1.0,
                -2.0 * cos_w0,
                1.0,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
        };

        Self {
            b0: (b0 / a0) as f32,
            b1: (b1 / a0) as f32,
            b2: (b2 / a0) as f32,
            a1: (a1 / a0) as f32,
            a2: (a2 / a0) as f32,
        }
    }

    /// Magnitude response in decibels at `freq`. Used by the UI to draw curves
    /// and by tests to verify designs.
    pub fn magnitude_db(&self, sample_rate: f32, freq: f32) -> f32 {
        let w = 2.0 * PI as f64 * freq as f64 / sample_rate as f64;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let (b0, b1, b2) = (self.b0 as f64, self.b1 as f64, self.b2 as f64);
        let (a1, a2) = (self.a1 as f64, self.a2 as f64);
        let num_re = b0 + b1 * c1 + b2 * c2;
        let num_im = -(b1 * s1 + b2 * s2);
        let den_re = 1.0 + a1 * c1 + a2 * c2;
        let den_im = -(a1 * s1 + a2 * s2);
        let num = num_re * num_re + num_im * num_im;
        let den = den_re * den_re + den_im * den_im;
        (10.0 * (num / den).log10()) as f32
    }
}

/// A single biquad section holding one channel of state.
#[derive(Debug, Clone)]
pub struct Biquad {
    c: BiquadCoefficients,
    z1: f32,
    z2: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self::new(BiquadCoefficients::IDENTITY)
    }
}

impl Biquad {
    pub fn new(c: BiquadCoefficients) -> Self {
        Self {
            c,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Replaces the coefficients while keeping filter state, so a running
    /// filter can be retuned without a click.
    #[inline]
    pub fn set_coefficients(&mut self, c: BiquadCoefficients) {
        self.c = c;
    }

    #[inline]
    pub fn coefficients(&self) -> &BiquadCoefficients {
        &self.c
    }

    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    #[inline(always)]
    pub fn tick(&mut self, x: f32) -> f32 {
        let c = &self.c;
        let y = c.b0 * x + self.z1;
        self.z1 = flush_denormal(c.b1 * x - c.a1 * y + self.z2);
        self.z2 = flush_denormal(c.b2 * x - c.a2 * y);
        y
    }

    #[inline]
    pub fn process(&mut self, buffer: &mut [f32]) {
        for s in buffer.iter_mut() {
            *s = self.tick(*s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    #[test]
    fn peak_hits_requested_gain_at_center() {
        let c = BiquadCoefficients::design(FilterKind::Peak, SR, 1_000.0, 1.0, 6.0);
        assert!((c.magnitude_db(SR, 1_000.0) - 6.0).abs() < 0.01);
        assert!(c.magnitude_db(SR, 20.0).abs() < 0.1);
    }

    #[test]
    fn high_pass_is_minus_3db_at_cutoff_with_butterworth_q() {
        let c = BiquadCoefficients::design(
            FilterKind::HighPass,
            SR,
            100.0,
            core::f32::consts::FRAC_1_SQRT_2,
            0.0,
        );
        assert!((c.magnitude_db(SR, 100.0) + 3.01).abs() < 0.05);
        assert!(c.magnitude_db(SR, 10_000.0).abs() < 0.01);
        assert!(c.magnitude_db(SR, 25.0) < -20.0);
    }

    #[test]
    fn shelves_reach_full_gain_in_their_band() {
        let lo = BiquadCoefficients::design(FilterKind::LowShelf, SR, 200.0, 0.707, -4.0);
        assert!((lo.magnitude_db(SR, 20.0) + 4.0).abs() < 0.1);
        let hi = BiquadCoefficients::design(FilterKind::HighShelf, SR, 8_000.0, 0.707, 3.0);
        assert!((hi.magnitude_db(SR, 20_000.0) - 3.0).abs() < 0.2);
    }

    #[test]
    fn processing_matches_designed_response() {
        // Drive a 1 kHz sine through a +6 dB bell and measure steady-state gain.
        let c = BiquadCoefficients::design(FilterKind::Peak, SR, 1_000.0, 1.0, 6.0);
        let mut f = Biquad::new(c);
        let n = 48_000;
        let mut peak = 0.0_f32;
        for i in 0..n {
            let x = (2.0 * PI * 1_000.0 * i as f32 / SR).sin();
            let y = f.tick(x);
            if i > n / 2 {
                peak = peak.max(y.abs());
            }
        }
        let db = 20.0 * peak.log10();
        assert!((db - 6.0).abs() < 0.05, "measured {db} dB");
    }

    #[test]
    fn identity_passes_signal() {
        let mut f = Biquad::default();
        let mut buf = [0.25_f32, -0.5, 1.0, 0.0];
        let orig = buf;
        f.process(&mut buf);
        assert_eq!(buf, orig);
    }
}
