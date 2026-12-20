//! Low-latency platform audio backends for Ovra.
//!
//! # Design
//!
//! The crate exposes one object-safe trait, [`Backend`], with two
//! implementations:
//!
//! * [`cpal_backend::CpalBackend`]: portable (PipeWire/ALSA on Linux, WASAPI on
//!   Windows) and always available.
//! * `wasapi_backend::WasapiBackend` (Windows only): event-driven WASAPI with
//!   `IAudioClient3` small shared periods, exclusive mode, MMCSS "Pro Audio"
//!   threads and per-process loopback capture.
//!
//! The trait is object-safe (callbacks are boxed) so that the engine can hold a
//! `Box<dyn Backend>` selected at run time. The generic convenience methods
//! (`impl FnMut` callbacks) live in [`BackendExt`], which is blanket
//! implemented for every `Backend`, including `dyn Backend`. Boxing happens
//! once at stream creation, never in the audio callback.
//!
//! All buffers handed to callbacks are interleaved `f32`. The backend converts
//! from the device format (int16, int24, int32, float) internally.
//!
//! # Negotiation
//!
//! A [`StreamConfig`] is a request. The negotiated values are reported in
//! [`StreamInfo`], which is also passed to every callback invocation. A backend
//! may deliver a different `sample_rate` or `channels` than requested when the
//! device refuses the request (exclusive mode) and may downgrade
//! [`ShareMode::SharedLowLatency`] to [`ShareMode::Shared`] (see
//! [`StreamInfo::fell_back`]).

use std::fmt;
use std::sync::mpsc::{Receiver, TryRecvError};

pub mod convert;
pub mod cpal_backend;
pub mod period;

#[cfg(windows)]
mod mmcss;
#[cfg(windows)]
pub mod wasapi_backend;

/// Which implementation serves a device or stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendKind {
    /// Native WASAPI (Windows).
    Wasapi,
    /// The cpal library.
    Cpal,
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BackendKind::Wasapi => "wasapi",
            BackendKind::Cpal => "cpal",
        })
    }
}

/// Stream direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    /// Capture (microphone, line in).
    Input,
    /// Render (speakers, virtual cable input).
    Output,
}

/// Opaque, persistable device identifier, valid for the backend that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceId(pub String);

impl DeviceId {
    /// The identifier as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A device as seen by a backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// Stable identifier to pass to `open_*`.
    pub id: DeviceId,
    /// Human-readable name.
    pub name: String,
    /// Capture or render.
    pub direction: Direction,
    /// Channel count of the default (shared mix) format.
    pub channels: u16,
    /// Sample rate of the default (shared mix) format, in Hz.
    pub default_sample_rate: u32,
    /// Smallest engine period in frames, when the backend can tell.
    pub min_period_frames: Option<u32>,
    /// Default engine period in frames, when the backend can tell.
    pub default_period_frames: Option<u32>,
    /// Smallest exclusive-mode period in frames, when the backend can tell.
    pub exclusive_min_period_frames: Option<u32>,
    /// True for the system default device of its direction.
    pub is_default: bool,
    /// Backend that enumerated the device.
    pub backend: BackendKind,
}

/// Sharing and latency mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ShareMode {
    /// Shared with the system mixer at the default engine period (about 10 ms).
    #[default]
    Shared,
    /// Shared, requesting the smallest period the engine supports
    /// (`IAudioClient3` on Windows). Falls back to [`ShareMode::Shared`].
    SharedLowLatency,
    /// Exclusive device access at the device minimum period. Bypasses the
    /// system mixer and locks the device for other applications.
    Exclusive,
}

/// Requested stream parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamConfig {
    /// Requested sample rate in Hz.
    pub sample_rate: u32,
    /// Requested channel count.
    pub channels: u16,
    /// Requested period in frames. `None` selects the minimum the mode allows
    /// (`SharedLowLatency`, `Exclusive`) or the system default (`Shared`).
    pub period_frames: Option<u32>,
    /// Sharing mode.
    pub mode: ShareMode,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            channels: 2,
            period_frames: None,
            mode: ShareMode::Shared,
        }
    }
}

/// Negotiated stream parameters, passed to every callback invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamInfo {
    /// Backend serving the stream.
    pub backend: BackendKind,
    /// Actual sample rate in Hz.
    pub sample_rate: u32,
    /// Actual channel count (interleaved).
    pub channels: u16,
    /// Actual engine period in frames (typical callback size).
    pub period_frames: u32,
    /// Device buffer size in frames.
    pub buffer_frames: u32,
    /// Stream latency in frames as reported by the backend (0 if unknown).
    pub latency_frames: u32,
    /// Actual sharing mode.
    pub mode: ShareMode,
    /// True when the requested mode was downgraded.
    pub fell_back: bool,
}

impl StreamInfo {
    /// Period duration in milliseconds.
    pub fn period_ms(&self) -> f64 {
        self.period_frames as f64 * 1000.0 / self.sample_rate.max(1) as f64
    }
}

/// Asynchronous stream failure, delivered through [`Stream::try_error`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamError {
    /// The device was unplugged, disabled or its format changed.
    DeviceInvalidated,
    /// Any other backend failure.
    Backend(String),
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StreamError::DeviceInvalidated => f.write_str("device invalidated"),
            StreamError::Backend(m) => write!(f, "backend error: {m}"),
        }
    }
}

/// Failure to enumerate devices or open a stream.
#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    /// No device matched.
    #[error("device not found: {0}")]
    DeviceNotFound(String),
    /// The backend does not implement the request.
    #[error("unsupported: {0}")]
    Unsupported(&'static str),
    /// No usable format could be negotiated.
    #[error("format negotiation failed: {0}")]
    Format(String),
    /// The device is held by another application (exclusive mode).
    #[error("device in use or exclusive mode not allowed (HRESULT 0x{0:08X})")]
    DeviceBusy(u32),
    /// Any other backend failure.
    #[error("{0}")]
    Backend(String),
}

/// Boxed output callback: fill the interleaved buffer.
pub type OutputCallback = Box<dyn FnMut(&mut [f32], StreamInfo) + Send + 'static>;
/// Boxed input callback: consume the interleaved buffer.
pub type InputCallback = Box<dyn FnMut(&mut [f32], StreamInfo) + Send + 'static>;

/// A running stream. Dropping it stops the stream and joins its thread.
pub struct Stream {
    info: StreamInfo,
    errors: Receiver<StreamError>,
    _guard: Box<dyn Send>,
}

impl fmt::Debug for Stream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stream").field("info", &self.info).finish()
    }
}

impl Stream {
    /// Builds a stream handle. `guard` stops the stream when dropped.
    pub fn new(info: StreamInfo, errors: Receiver<StreamError>, guard: Box<dyn Send>) -> Self {
        Self {
            info,
            errors,
            _guard: guard,
        }
    }

    /// The negotiated parameters.
    pub fn info(&self) -> StreamInfo {
        self.info
    }

    /// Returns the next pending asynchronous error, if any. Never blocks.
    pub fn try_error(&self) -> Option<StreamError> {
        match self.errors.try_recv() {
            Ok(e) => Some(e),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => None,
        }
    }

    /// The raw error channel, for `select`-style waiting.
    pub fn errors(&self) -> &Receiver<StreamError> {
        &self.errors
    }
}

/// A platform audio backend. Object-safe.
pub trait Backend: Send + Sync {
    /// Which implementation this is.
    fn kind(&self) -> BackendKind;

    /// Enumerates active devices of both directions.
    fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError>;

    /// Opens a render stream. `device = None` selects the system default.
    fn open_output_boxed(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        callback: OutputCallback,
    ) -> Result<Stream, BackendError>;

    /// Opens a capture stream. `device = None` selects the system default.
    fn open_input_boxed(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        callback: InputCallback,
    ) -> Result<Stream, BackendError>;

    /// Captures the audio rendered by one process (Windows 11 application
    /// loopback). `config` must name an explicit sample rate and channel count;
    /// the mode is ignored (always shared).
    fn open_process_loopback_boxed(
        &self,
        _pid: u32,
        _include_tree: bool,
        _config: StreamConfig,
        _callback: InputCallback,
    ) -> Result<Stream, BackendError> {
        Err(BackendError::Unsupported("process loopback"))
    }
}

/// Generic, ergonomic wrappers over the boxed [`Backend`] methods.
pub trait BackendExt: Backend {
    /// Opens a render stream with a closure callback.
    fn open_output(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        callback: impl FnMut(&mut [f32], StreamInfo) + Send + 'static,
    ) -> Result<Stream, BackendError> {
        self.open_output_boxed(device, config, Box::new(callback))
    }

    /// Opens a capture stream with a closure callback. The buffer is mutable
    /// only so backends can reuse scratch space; treat it as read-only input.
    fn open_input(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        callback: impl FnMut(&mut [f32], StreamInfo) + Send + 'static,
    ) -> Result<Stream, BackendError> {
        self.open_input_boxed(device, config, Box::new(callback))
    }

    /// Opens a per-process loopback capture stream.
    fn open_process_loopback(
        &self,
        pid: u32,
        include_tree: bool,
        config: StreamConfig,
        callback: impl FnMut(&mut [f32], StreamInfo) + Send + 'static,
    ) -> Result<Stream, BackendError> {
        self.open_process_loopback_boxed(pid, include_tree, config, Box::new(callback))
    }
}

impl<T: Backend + ?Sized> BackendExt for T {}

/// The best backend for this platform: native WASAPI on Windows, cpal elsewhere.
pub fn default_backend() -> Box<dyn Backend> {
    #[cfg(windows)]
    {
        Box::new(wasapi_backend::WasapiBackend::new())
    }
    #[cfg(not(windows))]
    {
        Box::new(cpal_backend::CpalBackend::new())
    }
}

/// The portable cpal backend, available on every platform.
pub fn cpal_backend() -> Box<dyn Backend> {
    Box::new(cpal_backend::CpalBackend::new())
}

/// Finds a device by exact id, then by case-insensitive name substring.
pub fn find_device<'a>(
    devices: &'a [DeviceInfo],
    direction: Direction,
    query: &str,
) -> Option<&'a DeviceInfo> {
    let of_dir = || devices.iter().filter(|d| d.direction == direction);
    if let Some(d) = of_dir().find(|d| d.id.as_str() == query) {
        return Some(d);
    }
    let q = query.to_lowercase();
    of_dir().find(|d| d.name.to_lowercase().contains(&q))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str, direction: Direction) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId(id.into()),
            name: name.into(),
            direction,
            channels: 2,
            default_sample_rate: 48_000,
            min_period_frames: None,
            default_period_frames: None,
            exclusive_min_period_frames: None,
            is_default: false,
            backend: BackendKind::Cpal,
        }
    }

    #[test]
    fn find_by_id_then_name() {
        let ds = vec![
            dev(
                "a",
                "CABLE Input (VB-Audio Virtual Cable)",
                Direction::Output,
            ),
            dev(
                "b",
                "CABLE Output (VB-Audio Virtual Cable)",
                Direction::Input,
            ),
        ];
        assert_eq!(
            find_device(&ds, Direction::Output, "cable input")
                .unwrap()
                .id
                .as_str(),
            "a"
        );
        assert_eq!(
            find_device(&ds, Direction::Input, "b").unwrap().id.as_str(),
            "b"
        );
        assert!(find_device(&ds, Direction::Input, "cable input").is_none());
    }

    #[test]
    fn period_ms() {
        let info = StreamInfo {
            backend: BackendKind::Cpal,
            sample_rate: 48_000,
            channels: 2,
            period_frames: 480,
            buffer_frames: 480,
            latency_frames: 0,
            mode: ShareMode::Shared,
            fell_back: false,
        };
        assert!((info.period_ms() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn trait_is_object_safe() {
        fn _takes(_: &dyn Backend) {}
    }
}
