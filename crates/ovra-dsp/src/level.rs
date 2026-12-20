//! Level conversions and pan laws.

/// The floor used when converting silence to decibels.
pub const MIN_DB: f32 = -144.0;

/// Converts decibels to linear gain. Values at or below [`MIN_DB`] map to zero.
#[inline]
pub fn db_to_gain(db: f32) -> f32 {
    if db <= MIN_DB {
        0.0
    } else {
        10.0_f32.powf(db * 0.05)
    }
}

/// Converts linear gain to decibels, clamped at [`MIN_DB`].
#[inline]
pub fn gain_to_db(gain: f32) -> f32 {
    if gain <= 0.0 {
        MIN_DB
    } else {
        (20.0 * gain.log10()).max(MIN_DB)
    }
}

/// Pan law applied when positioning a source in the stereo field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanLaw {
    /// Linear crossfade: center is -6 dB per side. Sums to unity in mono.
    Linear,
    /// Sine/cosine law: center is -3 dB per side. Constant perceived power.
    #[default]
    ConstantPower,
    /// Balance control: center is 0 dB per side, the far side is attenuated.
    Balance,
}

/// Returns `(left, right)` gains for a pan position in `[-1.0, 1.0]`.
#[inline]
pub fn pan_gains(pan: f32, law: PanLaw) -> (f32, f32) {
    let p = pan.clamp(-1.0, 1.0);
    match law {
        PanLaw::Linear => ((1.0 - p) * 0.5, (1.0 + p) * 0.5),
        PanLaw::ConstantPower => {
            let angle = (p + 1.0) * core::f32::consts::FRAC_PI_4;
            (angle.cos(), angle.sin())
        }
        PanLaw::Balance => {
            if p <= 0.0 {
                (1.0, 1.0 + p)
            } else {
                (1.0 - p, 1.0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_round_trip() {
        for db in [-60.0, -12.0, -6.0, 0.0, 6.0, 12.0] {
            assert!((gain_to_db(db_to_gain(db)) - db).abs() < 1e-3);
        }
        assert_eq!(db_to_gain(MIN_DB), 0.0);
        assert_eq!(gain_to_db(0.0), MIN_DB);
    }

    #[test]
    fn constant_power_center_is_minus_3db() {
        let (l, r) = pan_gains(0.0, PanLaw::ConstantPower);
        assert!((gain_to_db(l) + 3.01).abs() < 0.01);
        assert!((l - r).abs() < 1e-6);
        assert!((l * l + r * r - 1.0).abs() < 1e-5);
    }

    #[test]
    fn hard_pan_silences_opposite_side() {
        let (l, r) = pan_gains(-1.0, PanLaw::ConstantPower);
        assert!((l - 1.0).abs() < 1e-6 && r.abs() < 1e-6);
        let (l, r) = pan_gains(1.0, PanLaw::Balance);
        assert!(l.abs() < 1e-6 && (r - 1.0).abs() < 1e-6);
    }
}
