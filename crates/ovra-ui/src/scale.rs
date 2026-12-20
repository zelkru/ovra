//! Perceptual dB tapers shared by the meter and the fader.
//!
//! A taper is a monotonic piecewise-linear map between decibels and a
//! normalized position in `0.0..=1.0`. Piecewise maps invert exactly and give
//! the scale more resolution where the ear and the hand need it.

/// A piecewise-linear dB to position map.
#[derive(Debug, Clone, Copy)]
pub struct Taper {
    knots: &'static [(f32, f32)],
}

/// Fader taper: -60 dB at the bottom, 0 dB at 76% of the throw, +12 dB on top.
pub const FADER: Taper = Taper {
    knots: &[
        (-60.0, 0.0),
        (-40.0, 0.10),
        (-20.0, 0.34),
        (-10.0, 0.54),
        (0.0, 0.76),
        (6.0, 0.89),
        (12.0, 1.0),
    ],
};

/// Meter taper: 60 dB range, most of the height spent between -30 and 0.
pub const METER: Taper = Taper {
    knots: &[
        (-60.0, 0.0),
        (-40.0, 0.12),
        (-20.0, 0.46),
        (-10.0, 0.70),
        (-3.0, 0.92),
        (0.0, 1.0),
    ],
};

/// Compressor and gate plots use a plain linear scale.
pub fn linear_pos(db: f32, lo: f32, hi: f32) -> f32 {
    ((db - lo) / (hi - lo)).clamp(0.0, 1.0)
}

impl Taper {
    pub fn min_db(&self) -> f32 {
        self.knots[0].0
    }

    pub fn max_db(&self) -> f32 {
        self.knots[self.knots.len() - 1].0
    }

    /// Position for a level in dB. Clamped to the taper range.
    pub fn pos(&self, db: f32) -> f32 {
        let db = db.clamp(self.min_db(), self.max_db());
        for w in self.knots.windows(2) {
            let ((d0, p0), (d1, p1)) = (w[0], w[1]);
            if db <= d1 {
                return p0 + (p1 - p0) * (db - d0) / (d1 - d0);
            }
        }
        1.0
    }

    /// Level in dB for a position. Exact inverse of [`Taper::pos`].
    pub fn db(&self, pos: f32) -> f32 {
        let pos = pos.clamp(0.0, 1.0);
        for w in self.knots.windows(2) {
            let ((d0, p0), (d1, p1)) = (w[0], w[1]);
            if pos <= p1 {
                return d0 + (d1 - d0) * (pos - p0) / (p1 - p0);
            }
        }
        self.max_db()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_unity_sits_at_76_percent() {
        assert!((FADER.pos(0.0) - 0.76).abs() < 1e-6);
        assert!((FADER.db(0.76)).abs() < 1e-4);
    }

    #[test]
    fn tapers_round_trip() {
        for taper in [FADER, METER] {
            let mut db = taper.min_db();
            while db <= taper.max_db() {
                let back = taper.db(taper.pos(db));
                assert!((back - db).abs() < 1e-3, "{db} -> {back}");
                db += 0.7;
            }
        }
    }

    #[test]
    fn tapers_are_monotonic_and_clamped() {
        let mut last = -1.0;
        let mut db = -80.0;
        while db < 30.0 {
            let p = FADER.pos(db);
            assert!(p >= last);
            last = p;
            db += 0.25;
        }
        assert_eq!(FADER.pos(-100.0), 0.0);
        assert_eq!(FADER.pos(100.0), 1.0);
        assert_eq!(METER.pos(6.0), 1.0);
    }
}
