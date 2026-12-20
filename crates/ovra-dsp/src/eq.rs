//! Multi-band parametric equalizer.

use crate::biquad::{Biquad, BiquadCoefficients, FilterKind};

/// Number of bands available on every strip and bus equalizer.
pub const EQ_BANDS: usize = 8;

/// The user-facing definition of one band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqBand {
    pub enabled: bool,
    pub kind: FilterKind,
    pub freq: f32,
    pub q: f32,
    pub gain_db: f32,
}

impl Default for EqBand {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: FilterKind::Peak,
            freq: 1_000.0,
            q: 0.707,
            gain_db: 0.0,
        }
    }
}

impl EqBand {
    pub const fn new(kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> Self {
        Self {
            enabled: true,
            kind,
            freq,
            q,
            gain_db,
        }
    }

    fn coefficients(&self, sample_rate: f32) -> BiquadCoefficients {
        if self.enabled {
            BiquadCoefficients::design(self.kind, sample_rate, self.freq, self.q, self.gain_db)
        } else {
            BiquadCoefficients::IDENTITY
        }
    }
}

/// An `EQ_BANDS`-band parametric equalizer for `C` channels.
///
/// Disabled bands are skipped entirely, so an equalizer with two active
/// bands costs two biquads per channel.
#[derive(Debug, Clone)]
pub struct ParametricEq<const C: usize> {
    sample_rate: f32,
    bands: [EqBand; EQ_BANDS],
    filters: [[Biquad; EQ_BANDS]; C],
    active: [bool; EQ_BANDS],
    enabled: bool,
}

impl<const C: usize> ParametricEq<C> {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            bands: [EqBand::default(); EQ_BANDS],
            filters: core::array::from_fn(|_| core::array::from_fn(|_| Biquad::default())),
            active: [false; EQ_BANDS],
            enabled: true,
        }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn bands(&self) -> &[EqBand; EQ_BANDS] {
        &self.bands
    }

    /// Updates one band. Filter state is preserved for click-free retuning.
    pub fn set_band(&mut self, index: usize, band: EqBand) {
        let Some(slot) = self.bands.get_mut(index) else {
            return;
        };
        *slot = band;
        let c = band.coefficients(self.sample_rate);
        self.active[index] = band.enabled;
        for ch in self.filters.iter_mut() {
            ch[index].set_coefficients(c);
            if !band.enabled {
                ch[index].reset();
            }
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for i in 0..EQ_BANDS {
            self.set_band(i, self.bands[i]);
        }
    }

    /// Combined magnitude response of all enabled bands at `freq`.
    pub fn magnitude_db(&self, freq: f32) -> f32 {
        (0..EQ_BANDS)
            .filter(|&i| self.active[i])
            .map(|i| {
                self.filters[0][i]
                    .coefficients()
                    .magnitude_db(self.sample_rate, freq)
            })
            .sum()
    }

    /// Processes planar channel buffers in place.
    pub fn process(&mut self, channels: &mut [&mut [f32]; C]) {
        if !self.enabled {
            return;
        }
        for (ch, buf) in channels.iter_mut().enumerate() {
            for band in 0..EQ_BANDS {
                if self.active[band] {
                    self.filters[ch][band].process(buf);
                }
            }
        }
    }
}

/// A starting point for spoken voice: rumble removal, mud cut, presence lift,
/// and air. Tuned for a dynamic or condenser microphone at close distance.
pub fn broadcast_voice_preset() -> [EqBand; EQ_BANDS] {
    let mut bands = [EqBand::default(); EQ_BANDS];
    bands[0] = EqBand::new(FilterKind::HighPass, 80.0, 0.707, 0.0);
    bands[1] = EqBand::new(FilterKind::LowShelf, 150.0, 0.707, 1.5);
    bands[2] = EqBand::new(FilterKind::Peak, 350.0, 1.2, -3.0);
    bands[3] = EqBand::new(FilterKind::Peak, 3_500.0, 1.0, 2.5);
    bands[4] = EqBand::new(FilterKind::HighShelf, 10_000.0, 0.707, 2.0);
    bands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_eq_is_transparent() {
        let mut eq = ParametricEq::<2>::new(48_000.0);
        eq.set_band(0, EqBand::new(FilterKind::Peak, 1_000.0, 1.0, 12.0));
        eq.set_enabled(false);
        let mut l = [0.5_f32; 32];
        let mut r = [0.5_f32; 32];
        eq.process(&mut [&mut l, &mut r]);
        assert!(l.iter().chain(r.iter()).all(|&x| x == 0.5));
    }

    #[test]
    fn bands_sum_in_db() {
        let mut eq = ParametricEq::<1>::new(48_000.0);
        eq.set_band(0, EqBand::new(FilterKind::Peak, 1_000.0, 1.0, 3.0));
        eq.set_band(1, EqBand::new(FilterKind::Peak, 1_000.0, 1.0, 3.0));
        assert!((eq.magnitude_db(1_000.0) - 6.0).abs() < 0.01);
    }

    #[test]
    fn broadcast_preset_cuts_rumble_and_lifts_presence() {
        let mut eq = ParametricEq::<1>::new(48_000.0);
        for (i, b) in broadcast_voice_preset().into_iter().enumerate() {
            eq.set_band(i, b);
        }
        assert!(eq.magnitude_db(30.0) < -10.0);
        assert!(eq.magnitude_db(3_500.0) > 2.0);
    }
}
