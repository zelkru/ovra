//! Dynamics processors: noise gate and compressor.
//!
//! Both processors are stereo-linked: detection runs on the maximum absolute
//! value across channels, and the same gain is applied to every channel, so
//! the stereo image never shifts.

use crate::level::{db_to_gain, gain_to_db};

#[inline]
pub(crate) fn time_coeff(sample_rate: f32, ms: f32) -> f32 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1.0 / (ms * 0.001 * sample_rate)).exp()
    }
}

#[inline]
pub(crate) fn peak_across<const C: usize>(channels: &[&mut [f32]; C], i: usize) -> f32 {
    let mut m = 0.0_f32;
    for ch in channels.iter() {
        m = m.max(ch[i].abs());
    }
    m
}

/// Noise gate parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateParams {
    pub threshold_db: f32,
    /// Attenuation applied when closed, in dB (negative). `-80` is effectively silent.
    pub range_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    /// Hysteresis: the gate closes this many dB below the open threshold.
    pub hysteresis_db: f32,
}

impl Default for GateParams {
    fn default() -> Self {
        Self {
            threshold_db: -50.0,
            range_db: -80.0,
            attack_ms: 0.5,
            hold_ms: 50.0,
            release_ms: 120.0,
            hysteresis_db: 4.0,
        }
    }
}

/// A noise gate with hold and hysteresis.
#[derive(Debug, Clone)]
pub struct Gate {
    params: GateParams,
    sample_rate: f32,
    open_threshold: f32,
    close_threshold: f32,
    floor: f32,
    attack: f32,
    release: f32,
    hold_samples: u32,
    hold_counter: u32,
    gain: f32,
    open: bool,
}

impl Gate {
    pub fn new(sample_rate: f32, params: GateParams) -> Self {
        let mut g = Self {
            params,
            sample_rate,
            open_threshold: 0.0,
            close_threshold: 0.0,
            floor: 0.0,
            attack: 0.0,
            release: 0.0,
            hold_samples: 0,
            hold_counter: 0,
            gain: 0.0,
            open: false,
        };
        g.set_params(params);
        g.gain = g.floor;
        g
    }

    pub fn set_params(&mut self, p: GateParams) {
        self.params = p;
        self.open_threshold = db_to_gain(p.threshold_db);
        self.close_threshold = db_to_gain(p.threshold_db - p.hysteresis_db.max(0.0));
        self.floor = db_to_gain(p.range_db.min(0.0));
        self.attack = time_coeff(self.sample_rate, p.attack_ms);
        self.release = time_coeff(self.sample_rate, p.release_ms);
        self.hold_samples = (p.hold_ms.max(0.0) * 0.001 * self.sample_rate) as u32;
    }

    pub fn params(&self) -> &GateParams {
        &self.params
    }

    /// Current gain reduction in dB (0 when fully open). For metering.
    pub fn reduction_db(&self) -> f32 {
        gain_to_db(self.gain)
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn process<const C: usize>(&mut self, channels: &mut [&mut [f32]; C]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            let level = peak_across(channels, i);
            if level >= self.open_threshold {
                self.open = true;
                self.hold_counter = self.hold_samples;
            } else if self.open && level < self.close_threshold {
                if self.hold_counter > 0 {
                    self.hold_counter -= 1;
                } else {
                    self.open = false;
                }
            }
            let (target, coeff) = if self.open {
                (1.0, self.attack)
            } else {
                (self.floor, self.release)
            };
            self.gain = target + (self.gain - target) * coeff;
            for ch in channels.iter_mut() {
                ch[i] *= self.gain;
            }
        }
    }
}

/// Compressor parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub knee_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 3.0,
            knee_db: 6.0,
            attack_ms: 5.0,
            release_ms: 80.0,
            makeup_db: 0.0,
        }
    }
}

impl CompressorParams {
    /// Static gain computer: output level in dB for an input level in dB,
    /// with a quadratic soft knee.
    pub fn transfer_db(&self, input_db: f32) -> f32 {
        let t = self.threshold_db;
        let r = self.ratio.max(1.0);
        let w = self.knee_db.max(0.0);
        let over = input_db - t;
        if 2.0 * over < -w {
            input_db
        } else if w > 0.0 && 2.0 * over.abs() <= w {
            input_db + (1.0 / r - 1.0) * (over + w * 0.5).powi(2) / (2.0 * w)
        } else {
            t + over / r
        }
    }
}

/// A feed-forward, log-domain peak compressor with soft knee.
#[derive(Debug, Clone)]
pub struct Compressor {
    params: CompressorParams,
    sample_rate: f32,
    attack: f32,
    release: f32,
    makeup: f32,
    /// Smoothed gain reduction in dB (<= 0).
    reduction_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32, params: CompressorParams) -> Self {
        let mut c = Self {
            params,
            sample_rate,
            attack: 0.0,
            release: 0.0,
            makeup: 1.0,
            reduction_db: 0.0,
        };
        c.set_params(params);
        c
    }

    pub fn set_params(&mut self, p: CompressorParams) {
        self.params = p;
        self.attack = time_coeff(self.sample_rate, p.attack_ms);
        self.release = time_coeff(self.sample_rate, p.release_ms);
        self.makeup = db_to_gain(p.makeup_db);
    }

    pub fn params(&self) -> &CompressorParams {
        &self.params
    }

    /// Current gain reduction in dB (<= 0). For metering.
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db
    }

    pub fn process<const C: usize>(&mut self, channels: &mut [&mut [f32]; C]) {
        let frames = channels.first().map_or(0, |c| c.len());
        for i in 0..frames {
            let level_db = gain_to_db(peak_across(channels, i));
            let target = self.params.transfer_db(level_db) - level_db;
            // Attack when more reduction is needed, release otherwise.
            let coeff = if target < self.reduction_db {
                self.attack
            } else {
                self.release
            };
            self.reduction_db = target + (self.reduction_db - target) * coeff;
            let g = db_to_gain(self.reduction_db) * self.makeup;
            for ch in channels.iter_mut() {
                ch[i] *= g;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_curve_respects_ratio_above_knee() {
        let p = CompressorParams {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            ..Default::default()
        };
        assert_eq!(p.transfer_db(-30.0), -30.0);
        assert!((p.transfer_db(-8.0) - -17.0).abs() < 1e-4);
    }

    #[test]
    fn soft_knee_is_continuous() {
        let p = CompressorParams {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 10.0,
            ..Default::default()
        };
        for edge in [-25.0_f32, -15.0] {
            let a = p.transfer_db(edge - 1e-3);
            let b = p.transfer_db(edge + 1e-3);
            assert!((a - b).abs() < 1e-2, "discontinuity at {edge}");
        }
    }

    #[test]
    fn compressor_reduces_loud_steady_signal() {
        let sr = 48_000.0;
        let mut c = Compressor::new(
            sr,
            CompressorParams {
                threshold_db: -20.0,
                ratio: 4.0,
                knee_db: 0.0,
                attack_ms: 1.0,
                release_ms: 50.0,
                makeup_db: 0.0,
            },
        );
        let mut l = vec![0.5_f32; 4_800]; // about -6 dBFS
        let mut r = l.clone();
        c.process(&mut [&mut l, &mut r]);
        // Expected steady-state reduction: (-6.02 + 20) * (1/4 - 1) = -10.5 dB.
        assert!(
            (c.reduction_db() + 10.48).abs() < 0.2,
            "{}",
            c.reduction_db()
        );
    }

    #[test]
    fn gate_silences_noise_and_opens_on_signal() {
        let sr = 48_000.0;
        let mut g = Gate::new(sr, GateParams::default());
        let mut quiet = vec![0.001_f32; 9_600]; // -60 dBFS, below threshold
        g.process(&mut [&mut quiet]);
        assert!(quiet.last().unwrap().abs() < 1e-6);
        assert!(!g.is_open());

        let mut loud = vec![0.3_f32; 480];
        g.process(&mut [&mut loud]);
        assert!(g.is_open());
        assert!((loud.last().unwrap() - 0.3).abs() < 1e-3);
    }
}
