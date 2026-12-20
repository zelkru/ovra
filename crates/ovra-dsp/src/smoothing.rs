//! Parameter smoothing.

/// A one-pole exponential smoother for user-controlled parameters.
///
/// The smoother reaches about 99.3% of a step change after `time_ms`
/// (five time constants), which removes zipper noise from fader moves while
/// staying responsive.
#[derive(Debug, Clone)]
pub struct SmoothedValue {
    current: f32,
    target: f32,
    coeff: f32,
}

impl SmoothedValue {
    /// Creates a smoother settled at `value`.
    pub fn new(value: f32, sample_rate: f32, time_ms: f32) -> Self {
        let mut s = Self {
            current: value,
            target: value,
            coeff: 0.0,
        };
        s.set_time(sample_rate, time_ms);
        s
    }

    /// Reconfigures the smoothing time.
    pub fn set_time(&mut self, sample_rate: f32, time_ms: f32) {
        let samples = (time_ms * 0.001 * sample_rate / 5.0).max(1.0);
        self.coeff = (-1.0 / samples).exp();
    }

    /// Sets a new target. The output glides toward it.
    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Jumps to `value` immediately.
    #[inline]
    pub fn reset(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }

    /// The value the smoother is moving toward.
    #[inline]
    pub fn target(&self) -> f32 {
        self.target
    }

    /// Returns `true` once the output is indistinguishable from the target.
    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.current - self.target).abs() < 1.0e-6
    }

    /// Advances one sample and returns the smoothed value.
    #[inline(always)]
    pub fn tick(&mut self) -> f32 {
        self.current = self.target + (self.current - self.target) * self.coeff;
        if self.is_settled() {
            self.current = self.target;
        }
        self.current
    }

    /// Multiplies `buffer` by the smoothed value, taking the constant fast path
    /// when the smoother has settled.
    #[inline]
    pub fn apply(&mut self, buffer: &mut [f32]) {
        if self.is_settled() {
            let g = self.target;
            if g == 1.0 {
                return;
            }
            for s in buffer.iter_mut() {
                *s *= g;
            }
        } else {
            for s in buffer.iter_mut() {
                *s *= self.tick();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converges_within_configured_time() {
        let sr = 48_000.0;
        let mut s = SmoothedValue::new(0.0, sr, 10.0);
        s.set_target(1.0);
        let samples = (0.010 * sr) as usize;
        let mut v = 0.0;
        for _ in 0..samples {
            v = s.tick();
        }
        assert!(v > 0.99, "value after 10 ms was {v}");
    }

    #[test]
    fn settled_apply_is_exact() {
        let mut s = SmoothedValue::new(0.5, 48_000.0, 5.0);
        let mut buf = [1.0_f32; 64];
        s.apply(&mut buf);
        assert!(buf.iter().all(|&x| x == 0.5));
    }
}
