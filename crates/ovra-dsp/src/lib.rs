//! Real-time safe DSP primitives for the Ovra mixing engine.
//!
//! Every type in this crate follows the same contract:
//!
//! * Construction and configuration may allocate. Processing never does.
//! * `process*` methods are deterministic, branch-light, and free of locks,
//!   syscalls, and panics for finite input.
//! * Parameters that the user can move at audio rate are smoothed internally,
//!   so automation and fader moves never produce zipper noise.

#![forbid(unsafe_code)]

pub mod biquad;
pub mod deesser;
pub mod delay;
pub mod dynamics;
pub mod eq;
pub mod level;
pub mod limiter;
pub mod meter;
pub mod resample;
pub mod smoothing;

pub use biquad::{Biquad, BiquadCoefficients, FilterKind};
pub use deesser::{DeEsser, DeEsserParams};
pub use delay::DelayLine;
pub use dynamics::{Compressor, CompressorParams, Gate, GateParams};
pub use eq::{EqBand, ParametricEq, EQ_BANDS};
pub use level::{db_to_gain, gain_to_db, pan_gains, PanLaw};
pub use limiter::{Limiter, LimiterParams};
pub use meter::{MeterReading, MeterTap, SharedMeter};
pub use resample::StereoResampler;
pub use smoothing::SmoothedValue;

/// Values below this magnitude are flushed to zero in feedback paths to keep
/// the CPU out of denormal arithmetic regardless of the FPU mode.
pub const DENORMAL_THRESHOLD: f32 = 1.0e-20;

/// Flushes denormal values to zero.
#[inline(always)]
pub fn flush_denormal(x: f32) -> f32 {
    if x.abs() < DENORMAL_THRESHOLD {
        0.0
    } else {
        x
    }
}
