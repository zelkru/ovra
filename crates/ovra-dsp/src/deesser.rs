//! De-esser: a split-band sibilance reducer.
//!
//! A band-pass sidechain (default 6.5 kHz, covering roughly 4 to 9 kHz)
//! detects sibilant energy. When it exceeds the threshold, only that band is
//! attenuated: the output is `x - band * (1 - g)`, so everything outside the
//! sidechain band passes untouched. A wideband mode applies `g` to the whole
//! signal instead. Detection is stereo-linked (maximum across channels) and
//! one gain is applied to every channel.

use crate::biquad::{Biquad, BiquadCoefficients, FilterKind};
use crate::dynamics::time_coeff;
use crate::level::{db_to_gain, gain_to_db};

/// Time constant of the sidechain peak envelope, in milliseconds. Short enough
/// to follow sibilants, long enough to bridge the cycles of a 4 kHz tone.
const DETECTOR_DECAY_MS: f32 = 1.0;

/// De-esser parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeEsserParams {
    /// Sidechain band-pass center frequency in Hz (4000 to 9000 typical).
    pub center_hz: f32,
    /// Sidechain band-pass Q. Higher is narrower.
    pub q: f32,
    /// Band level above which reduction starts, in dBFS.
    pub threshold_db: f32,
    /// Maximum reduction in dB (positive number).
    pub max_reduction_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// Attenuate the whole signal instead of only the sidechain band.
    pub wideband: bool,
}

impl Default for DeEsserParams {
    fn default() -> Self {
        Self {
            center_hz: 6_500.0,
            q: 1.4,
            threshold_db: -30.0,
            max_reduction_db: 8.0,
            attack_ms: 0.5,
            release_ms: 40.0,
            wideband: false,
        }
    }
}

/// A stereo-linked split-band de-esser for `C` channels.
#[derive(Debug, Clone)]
pub struct DeEsser<const C: usize> {
    params: DeEsserParams,
    sample_rate: f32,
    filters: [Biquad; C],
    threshold_db: f32,
    max_reduction_db: f32,
    attack: f32,
    release: f32,
    detector_decay: f32,
    envelope: f32,
    /// Smoothed gain reduction in dB (<= 0).
    reduction_db: f32,
}

impl<const C: usize> DeEsser<C> {
    pub fn new(sample_rate: f32, params: DeEsserParams) -> Self {
        let mut d = Self {
            params,
            sample_rate,
            filters: core::array::from_fn(|_| Biquad::default()),
            threshold_db: 0.0,
            max_reduction_db: 0.0,
            attack: 0.0,
            release: 0.0,
            detector_decay: time_coeff(sample_rate, DETECTOR_DECAY_MS),
            envelope: 0.0,
            reduction_db: 0.0,
        };
        d.set_params(params);
        d
    }

    /// Applies new parameters. Filter and envelope state is preserved.
    pub fn set_params(&mut self, p: DeEsserParams) {
        self.params = p;
        self.threshold_db = p.threshold_db;
        self.max_reduction_db = p.max_reduction_db.max(0.0);
        self.attack = time_coeff(self.sample_rate, p.attack_ms);
        self.release = time_coeff(self.sample_rate, p.release_ms);
        let c = BiquadCoefficients::design(
            FilterKind::BandPass,
            self.sample_rate,
            p.center_hz,
            p.q,
            0.0,
        );
        for f in self.filters.iter_mut() {
            f.set_coefficients(c);
        }
    }

    pub fn params(&self) -> &DeEsserParams {
        &self.params
    }

    /// Clears filter and envelope state.
    pub fn reset(&mut self) {
        for f in self.filters.iter_mut() {
            f.reset();
        }
        self.envelope = 0.0;
        self.reduction_db = 0.0;
    }

    /// Current gain reduction in dB (<= 0). For metering.
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    /// Processes planar channel buffers in place.
    pub fn process(&mut self, channels: &mut [&mut [f32]; C]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            // Sidechain band signal per channel, kept for the split-band mix.
            let mut band = [0.0_f32; C];
            for (ch, b) in band.iter_mut().enumerate() {
                *b = self.filters[ch].tick(channels[ch][i]);
            }
            let mut level = 0.0_f32;
            for b in band.iter() {
                level = level.max(b.abs());
            }
            self.envelope = level.max(self.envelope * self.detector_decay);
            if self.envelope < 1.0e-20 {
                self.envelope = 0.0;
            }

            let over = gain_to_db(self.envelope) - self.threshold_db;
            let target = -over.clamp(0.0, self.max_reduction_db);
            let coeff = if target < self.reduction_db {
                self.attack
            } else {
                self.release
            };
            self.reduction_db = target + (self.reduction_db - target) * coeff;
            if self.reduction_db > -1.0e-4 && target == 0.0 {
                self.reduction_db = 0.0;
            }

            if self.reduction_db == 0.0 {
                continue;
            }
            let g = db_to_gain(self.reduction_db);
            if self.params.wideband {
                for ch in channels.iter_mut() {
                    ch[i] *= g;
                }
            } else {
                let k = 1.0 - g;
                for (ch, b) in channels.iter_mut().zip(band.iter()) {
                    ch[i] -= b * k;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::f64::consts::PI;

    const SR: f32 = 48_000.0;

    fn tone(freq: f64, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * PI * freq * i as f64 / SR as f64).sin() as f32)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn params() -> DeEsserParams {
        DeEsserParams {
            threshold_db: -20.0,
            max_reduction_db: 6.0,
            ..Default::default()
        }
    }

    #[test]
    fn sibilant_tone_is_reduced_by_configured_amount() {
        let mut d = DeEsser::<2>::new(SR, params());
        let mut l = tone(6_500.0, 0.5, 24_000);
        let mut r = l.clone();
        let reference = rms(&l[12_000..]);
        d.process(&mut [&mut l, &mut r]);
        let reduction = 20.0 * (rms(&l[12_000..]) / reference).log10();
        assert!((reduction + 6.0).abs() < 0.3, "reduction {reduction}");
        assert!((d.reduction_db() + 6.0).abs() < 0.1);
    }

    #[test]
    fn low_tone_passes_untouched() {
        let mut d = DeEsser::<1>::new(SR, params());
        let original = tone(300.0, 0.5, 24_000);
        let mut x = original.clone();
        d.process(&mut [&mut x]);
        assert_eq!(x, original);
        assert_eq!(d.reduction_db(), 0.0);
    }

    #[test]
    fn split_band_leaves_lows_alone_while_reducing_highs() {
        let mut d = DeEsser::<1>::new(SR, params());
        let low = tone(300.0, 0.1, 24_000);
        let high = tone(6_500.0, 0.5, 24_000);
        let mut x: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
        d.process(&mut [&mut x]);
        // Subtract the (reduced) high tone and check the low tone remains.
        let residual: Vec<f32> = x[12_000..]
            .iter()
            .zip(&high[12_000..])
            .map(|(y, h)| y - h * 0.5011872)
            .collect();
        let err: Vec<f32> = residual
            .iter()
            .zip(&low[12_000..])
            .map(|(a, b)| a - b)
            .collect();
        assert!(rms(&err) < 0.01, "residual rms {}", rms(&err));
    }

    #[test]
    fn wideband_mode_reduces_everything() {
        let mut d = DeEsser::<1>::new(
            SR,
            DeEsserParams {
                wideband: true,
                ..params()
            },
        );
        let mut x: Vec<f32> = tone(6_500.0, 0.5, 24_000)
            .iter()
            .zip(tone(300.0, 0.2, 24_000))
            .map(|(a, b)| a + b)
            .collect();
        let before = rms(&x[12_000..]);
        d.process(&mut [&mut x]);
        let ratio_db = 20.0 * (rms(&x[12_000..]) / before).log10();
        assert!((ratio_db + 6.0).abs() < 0.5, "{ratio_db}");
    }

    #[test]
    fn reduction_releases_after_signal_stops() {
        let mut d = DeEsser::<1>::new(SR, params());
        let mut x = tone(6_500.0, 0.5, 9_600);
        d.process(&mut [&mut x]);
        assert!(d.reduction_db() < -5.0);
        let mut silence = vec![0.0_f32; 24_000];
        d.process(&mut [&mut silence]);
        assert_eq!(d.reduction_db(), 0.0);
    }
}
