//! The Ovra control protocol.
//!
//! Every client (the interface, the CLI, MIDI, the remote API) changes the
//! console exclusively through [`Command`]s and observes it through
//! [`Event`]s. Commands are `Copy` and fixed-size so they cross the lock-free
//! queue into the audio thread without allocation.
//!
//! Strips and buses are addressed by their index in the active scene. The
//! session layer translates stable scene ids into indices before sending.

#![forbid(unsafe_code)]

pub use ovra_scene::{CompressorConfig, EqBandConfig, GateConfig};

pub mod recall;

/// Index of a strip in the active scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StripIndex(pub u16);

/// Index of a bus in the active scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BusIndex(pub u16);

/// A change to the running console.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    SetStripGain {
        strip: StripIndex,
        db: f32,
    },
    SetStripPan {
        strip: StripIndex,
        pan: f32,
    },
    SetStripMute {
        strip: StripIndex,
        mute: bool,
    },
    SetStripSolo {
        strip: StripIndex,
        solo: bool,
    },
    SetStripMono {
        strip: StripIndex,
        mono: bool,
    },
    SetRoute {
        strip: StripIndex,
        bus: BusIndex,
        enabled: bool,
    },
    SetStripGate {
        strip: StripIndex,
        gate: GateConfig,
    },
    SetStripCompressor {
        strip: StripIndex,
        compressor: CompressorConfig,
    },
    SetStripEqEnabled {
        strip: StripIndex,
        enabled: bool,
    },
    SetStripEqBand {
        strip: StripIndex,
        band: u8,
        config: EqBandConfig,
    },

    SetBusGain {
        bus: BusIndex,
        db: f32,
    },
    SetBusMute {
        bus: BusIndex,
        mute: bool,
    },
    SetBusMono {
        bus: BusIndex,
        mono: bool,
    },
    SetBusEqEnabled {
        bus: BusIndex,
        enabled: bool,
    },
    SetBusEqBand {
        bus: BusIndex,
        band: u8,
        config: EqBandConfig,
    },
}

/// Something the engine reports to its clients.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The engine started processing.
    Started {
        sample_rate: u32,
        buffer_frames: u32,
    },
    /// The engine stopped.
    Stopped,
    /// A device missed its deadline. `count` is cumulative.
    Xrun { device: String, count: u64 },
    /// A device disappeared. The engine continues on remaining devices.
    DeviceLost { device: String },
    /// A previously lost device is back and reattached.
    DeviceRestored { device: String },
    /// A privacy bus was opened by an explicit user action.
    PrivacyBusOpened { bus: BusIndex },
    /// A command could not be applied.
    Rejected { reason: String },
}

/// Fixed capacity of the command queue into the audio thread. Sized to absorb
/// a full scene recall (every parameter of every strip and bus) in one burst.
pub const COMMAND_QUEUE_CAPACITY: usize = 4096;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_small_enough_for_the_rt_queue() {
        // Keep commands within a cache line pair so a burst of thousands
        // fits comfortably in L2.
        assert!(core::mem::size_of::<Command>() <= 64);
    }
}
