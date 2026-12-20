//! Multi-channel sample delay line.
//!
//! Used for per-bus alignment and plugin delay compensation. Capacity is fixed
//! at construction; the delay itself can change at runtime without
//! allocation. A change of delay is a hard jump of the read position, so it
//! may click: apply it while the path is muted or silent.

/// A fixed-capacity delay line for `C` channels.
#[derive(Debug, Clone)]
pub struct DelayLine<const C: usize> {
    buffers: [Vec<f32>; C],
    write: usize,
    delay: usize,
}

impl<const C: usize> DelayLine<C> {
    /// Creates a delay line able to delay by up to `max_delay_samples`.
    /// The delay starts at zero.
    pub fn new(max_delay_samples: usize) -> Self {
        let len = max_delay_samples + 1;
        Self {
            buffers: core::array::from_fn(|_| vec![0.0; len]),
            write: 0,
            delay: 0,
        }
    }

    /// The largest supported delay in samples.
    pub fn max_delay_samples(&self) -> usize {
        self.buffers.first().map_or(0, |b| b.len() - 1)
    }

    /// The current delay in samples.
    pub fn delay_samples(&self) -> usize {
        self.delay
    }

    /// Sets the delay, clamped to the capacity. Never allocates.
    pub fn set_delay_samples(&mut self, samples: usize) {
        self.delay = samples.min(self.max_delay_samples());
    }

    /// Clears the delayed audio.
    pub fn reset(&mut self) {
        for b in self.buffers.iter_mut() {
            b.fill(0.0);
        }
        self.write = 0;
    }

    /// Delays planar channel buffers in place.
    pub fn process(&mut self, channels: &mut [&mut [f32]; C]) {
        let frames = channels.first().map_or(0, |c| c.len());
        let len = self.buffers.first().map_or(1, |b| b.len());
        let mut w = self.write;
        for i in 0..frames {
            let read = if w >= self.delay {
                w - self.delay
            } else {
                w + len - self.delay
            };
            for (ch, buf) in channels.iter_mut().zip(self.buffers.iter_mut()) {
                buf[w] = ch[i];
                ch[i] = buf[read];
            }
            w += 1;
            if w == len {
                w = 0;
            }
        }
        self.write = w;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impulse_is_delayed_by_exact_sample_count() {
        for delay in [0_usize, 1, 7, 100, 255] {
            let mut d = DelayLine::<2>::new(256);
            d.set_delay_samples(delay);
            let mut l = vec![0.0_f32; 600];
            l[3] = 1.0;
            let mut r = vec![0.0_f32; 600];
            r[10] = -0.5;
            d.process(&mut [&mut l, &mut r]);
            assert_eq!(l.iter().position(|&v| v == 1.0), Some(3 + delay));
            assert_eq!(r.iter().position(|&v| v == -0.5), Some(10 + delay));
            assert_eq!(l.iter().filter(|&&v| v != 0.0).count(), 1);
        }
    }

    #[test]
    fn delay_is_continuous_across_blocks() {
        let mut d = DelayLine::<1>::new(64);
        d.set_delay_samples(37);
        let input: Vec<f32> = (1..=500).map(|v| v as f32).collect();
        let mut out = Vec::new();
        for chunk in input.chunks(61) {
            let mut b = chunk.to_vec();
            d.process(&mut [&mut b]);
            out.extend(b);
        }
        assert!(out[..37].iter().all(|&v| v == 0.0));
        assert_eq!(&out[37..], &input[..500 - 37]);
    }

    #[test]
    fn delay_is_clamped_and_can_change_at_runtime() {
        let mut d = DelayLine::<1>::new(16);
        d.set_delay_samples(1_000);
        assert_eq!(d.delay_samples(), 16);
        d.set_delay_samples(4);
        let mut x = vec![0.0_f32; 32];
        x[0] = 1.0;
        d.process(&mut [&mut x]);
        assert_eq!(x[4], 1.0);
    }

    #[test]
    fn reset_clears_tail() {
        let mut d = DelayLine::<1>::new(16);
        d.set_delay_samples(8);
        let mut x = vec![1.0_f32; 4];
        d.process(&mut [&mut x]);
        d.reset();
        let mut y = vec![0.0_f32; 16];
        d.process(&mut [&mut y]);
        assert!(y.iter().all(|&v| v == 0.0));
    }
}
