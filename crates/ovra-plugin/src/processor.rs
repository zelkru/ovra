//! Format-agnostic real-time insert processing.

/// Audio configuration fixed at activation time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProcessConfig {
    /// Sample rate in Hz.
    pub sample_rate: f64,
    /// Largest block the audio thread will ever pass to `process`.
    pub max_block_size: u32,
}

impl ProcessConfig {
    /// Build a configuration, clamping the block size to at least 1.
    pub fn new(sample_rate: f64, max_block_size: u32) -> Self {
        Self {
            sample_rate,
            max_block_size: max_block_size.max(1),
        }
    }
}

/// Something that can sit in an insert slot of a strip or bus.
///
/// `process` runs on the audio thread: it must not allocate, lock, or block.
/// Implementations preallocate everything during construction/activation.
pub trait InsertProcessor: Send {
    /// Process a stereo block in place. Both channels have the same length,
    /// at most the activation `max_block_size`; longer blocks are split
    /// internally. Plugin failures degrade to pass-through, never a panic.
    fn process(&mut self, channels: &mut [&mut [f32]; 2]);

    /// Latency this processor adds, in samples. Stable between activations.
    fn latency_samples(&self) -> u32;

    /// Clear internal state (reverb tails, filters). Called on transport-like
    /// events such as unmuting or bypass toggles.
    fn reset(&mut self);
}

/// Splits `0..len` into `(offset, chunk_len)` pieces of at most `max`.
pub(crate) fn chunks(len: usize, max: usize) -> impl Iterator<Item = (usize, usize)> {
    let max = max.max(1);
    (0..len)
        .step_by(max)
        .map(move |off| (off, (len - off).min(max)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunking() {
        let v: Vec<_> = chunks(10, 4).collect();
        assert_eq!(v, vec![(0, 4), (4, 4), (8, 2)]);
        assert_eq!(chunks(0, 4).count(), 0);
        assert_eq!(chunks(3, 8).collect::<Vec<_>>(), vec![(0, 3)]);
    }

    #[test]
    fn config_clamps() {
        assert_eq!(ProcessConfig::new(48000.0, 0).max_block_size, 1);
    }
}
