//! Level metering with lock-free publication to the user interface.
//!
//! The audio thread accumulates peak and mean-square values per block and
//! publishes them through relaxed atomics. The UI reads the latest values at
//! its own frame rate and owns ballistics such as peak hold and decay, so the
//! audio thread does no presentation work.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Maximum number of channels a single meter tracks.
pub const METER_CHANNELS: usize = 2;

/// One snapshot of a meter, in linear units.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MeterReading {
    pub peak: [f32; METER_CHANNELS],
    pub rms: [f32; METER_CHANNELS],
}

/// The shared half of a meter. Cheap to clone and safe to read from any thread.
#[derive(Debug, Default)]
pub struct SharedMeter {
    peak: [AtomicU32; METER_CHANNELS],
    rms: [AtomicU32; METER_CHANNELS],
}

impl SharedMeter {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Reads the meter. `peak` is the highest absolute sample since the
    /// previous `read` (the accumulator is reset), so a reader polling at any
    /// rate never misses a transient. `rms` is the latest integrated value.
    pub fn read(&self) -> MeterReading {
        let mut r = MeterReading::default();
        for ch in 0..METER_CHANNELS {
            r.peak[ch] = f32::from_bits(self.peak[ch].swap(0, Ordering::Relaxed));
            r.rms[ch] = f32::from_bits(self.rms[ch].load(Ordering::Relaxed));
        }
        r
    }
}

/// The audio-thread half of a meter.
///
/// RMS is integrated over a sliding window of roughly 300 ms using a one-pole
/// average of the squared signal, matching common VU-style integration.
#[derive(Debug)]
pub struct MeterTap {
    shared: Arc<SharedMeter>,
    ms: [f32; METER_CHANNELS],
    coeff: f32,
}

impl MeterTap {
    pub fn new(shared: Arc<SharedMeter>, sample_rate: f32) -> Self {
        let window = 0.3 * sample_rate;
        Self {
            shared,
            ms: [0.0; METER_CHANNELS],
            coeff: (-1.0 / window).exp(),
        }
    }

    pub fn shared(&self) -> &Arc<SharedMeter> {
        &self.shared
    }

    /// Measures one block of planar audio and publishes the result.
    pub fn measure(&mut self, channels: &[&[f32]]) {
        for (ch, buf) in channels.iter().take(METER_CHANNELS).enumerate() {
            let mut peak = 0.0_f32;
            let mut ms = self.ms[ch];
            for &s in buf.iter() {
                peak = peak.max(s.abs());
                ms = s * s + (ms - s * s) * self.coeff;
            }
            self.ms[ch] = crate::flush_denormal(ms);
            // Non-negative IEEE 754 floats order like their bit patterns, so an
            // integer max on the bits is a float max on the values.
            self.shared.peak[ch].fetch_max(peak.to_bits(), Ordering::Relaxed);
            self.shared.rms[ch].store(self.ms[ch].sqrt().to_bits(), Ordering::Relaxed);
        }
    }

    /// Publishes silence, for muted or bypassed sources.
    pub fn clear(&mut self) {
        self.ms = [0.0; METER_CHANNELS];
        for ch in 0..METER_CHANNELS {
            self.shared.peak[ch].store(0.0_f32.to_bits(), Ordering::Relaxed);
            self.shared.rms[ch].store(0.0_f32.to_bits(), Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_peak_and_converging_rms() {
        let shared = SharedMeter::new();
        let mut tap = MeterTap::new(shared.clone(), 48_000.0);
        let buf: Vec<f32> = (0..48_000)
            .map(|i| (2.0 * core::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin())
            .collect();
        tap.measure(&[&buf, &buf]);
        let r = shared.read();
        assert!((r.peak[0] - 1.0).abs() < 1e-3);
        assert!((r.rms[1] - core::f32::consts::FRAC_1_SQRT_2).abs() < 0.02);
    }

    #[test]
    fn peak_accumulates_between_reads_and_resets() {
        let shared = SharedMeter::new();
        let mut tap = MeterTap::new(shared.clone(), 48_000.0);
        tap.measure(&[&[0.9], &[0.0]]);
        tap.measure(&[&[0.1], &[0.0]]);
        // The transient from the first block survives the quieter second block.
        assert_eq!(shared.read().peak[0], 0.9);
        // Reading resets the accumulator.
        assert_eq!(shared.read().peak[0], 0.0);
    }
}
