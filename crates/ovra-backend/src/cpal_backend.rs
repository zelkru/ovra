//! Portable backend built on cpal 0.18. Used on Linux and as a Windows fallback.
//!
//! cpal streams are not `Send` on every platform, so each stream is created on
//! a dedicated thread that parks until the [`Stream`] handle is dropped.

use std::str::FromStr;
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::{
    Backend, BackendError, BackendKind, DeviceId, DeviceInfo, Direction, InputCallback,
    OutputCallback, ShareMode, Stream, StreamConfig, StreamError, StreamInfo,
};

/// cpal-based backend.
#[derive(Debug, Default, Clone, Copy)]
pub struct CpalBackend;

impl CpalBackend {
    /// Creates the backend.
    pub fn new() -> Self {
        Self
    }
}

fn name_of(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unnamed device>".into())
}

fn id_of(device: &cpal::Device) -> Option<String> {
    device.id().ok().map(|i| i.to_string())
}

fn resolve(
    host: &cpal::Host,
    device: Option<&DeviceId>,
    direction: Direction,
) -> Result<cpal::Device, BackendError> {
    match device {
        Some(id) => {
            let parsed = cpal::DeviceId::from_str(id.as_str())
                .map_err(|e| BackendError::DeviceNotFound(format!("{id}: {e}")))?;
            host.device_by_id(&parsed)
                .ok_or_else(|| BackendError::DeviceNotFound(id.to_string()))
        }
        None => match direction {
            Direction::Input => host.default_input_device(),
            Direction::Output => host.default_output_device(),
        }
        .ok_or_else(|| BackendError::DeviceNotFound("system default".into())),
    }
}

fn describe(
    device: &cpal::Device,
    direction: Direction,
    default_id: &Option<String>,
) -> Option<DeviceInfo> {
    let config = match direction {
        Direction::Input => device.default_input_config(),
        Direction::Output => device.default_output_config(),
    }
    .ok()?;
    let id = id_of(device)?;
    let (min, _) = match config.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => (Some(*min), Some(*max)),
        cpal::SupportedBufferSize::Unknown => (None, None),
    };
    Some(DeviceInfo {
        is_default: default_id.as_deref() == Some(id.as_str()),
        id: DeviceId(id),
        name: name_of(device),
        direction,
        channels: config.channels(),
        default_sample_rate: config.sample_rate(),
        min_period_frames: min,
        default_period_frames: None,
        exclusive_min_period_frames: None,
        backend: BackendKind::Cpal,
    })
}

/// Stops the owning thread (and thereby the cpal stream) on drop.
struct ThreadGuard {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ThreadGuard {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

type Builder = Box<
    dyn FnOnce(
            &cpal::Device,
            cpal::StreamConfig,
            Sender<StreamError>,
        ) -> Result<cpal::Stream, cpal::Error>
        + Send,
>;

fn spawn_stream(
    device_id: Option<DeviceId>,
    direction: Direction,
    config: StreamConfig,
    make_builder: impl FnOnce(StreamInfo) -> Builder + Send + 'static,
) -> Result<Stream, BackendError> {
    let (ready_tx, ready_rx) = mpsc::channel::<Result<StreamInfo, BackendError>>();
    let (err_tx, err_rx) = mpsc::channel::<StreamError>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();

    let thread = std::thread::Builder::new()
        .name("ovra-cpal-stream".into())
        .spawn(move || {
            let setup = (|| {
                let host = cpal::default_host();
                let device = resolve(&host, device_id.as_ref(), direction)?;
                let default = match direction {
                    Direction::Input => device.default_input_config(),
                    Direction::Output => device.default_output_config(),
                }
                .map_err(|e| BackendError::Backend(e.to_string()))?;
                let mut cfg = default.config();
                cfg.channels = config.channels;
                cfg.sample_rate = config.sample_rate;
                let mut buffer_frames = 0;
                if let Some(p) = config.period_frames {
                    cfg.buffer_size = cpal::BufferSize::Fixed(p);
                    buffer_frames = p;
                }
                let info = StreamInfo {
                    backend: BackendKind::Cpal,
                    sample_rate: cfg.sample_rate,
                    channels: cfg.channels,
                    period_frames: buffer_frames,
                    buffer_frames,
                    latency_frames: 0,
                    mode: ShareMode::Shared,
                    fell_back: config.mode != ShareMode::Shared,
                };
                let build = make_builder(info);
                let stream = build(&device, cfg, err_tx)
                    .map_err(|e| BackendError::Backend(e.to_string()))?;
                stream
                    .play()
                    .map_err(|e| BackendError::Backend(e.to_string()))?;
                Ok::<_, BackendError>((stream, info))
            })();
            match setup {
                Ok((stream, info)) => {
                    let _ = ready_tx.send(Ok(info));
                    // Blocks until the guard drops its sender.
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })
        .map_err(|e| BackendError::Backend(e.to_string()))?;

    let info = ready_rx
        .recv()
        .map_err(|_| BackendError::Backend("stream thread terminated".into()))??;
    let guard = ThreadGuard {
        stop: Some(stop_tx),
        thread: Some(thread),
    };
    Ok(Stream::new(info, err_rx, Box::new(guard)))
}

fn map_error(e: cpal::Error) -> StreamError {
    match e.kind() {
        cpal::ErrorKind::DeviceNotAvailable => StreamError::DeviceInvalidated,
        _ => StreamError::Backend(e.to_string()),
    }
}

impl Backend for CpalBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Cpal
    }

    fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        let host = cpal::default_host();
        let default_in = host.default_input_device().and_then(|d| id_of(&d));
        let default_out = host.default_output_device().and_then(|d| id_of(&d));
        let mut out = Vec::new();
        for d in host
            .input_devices()
            .map_err(|e| BackendError::Backend(e.to_string()))?
        {
            out.extend(describe(&d, Direction::Input, &default_in));
        }
        for d in host
            .output_devices()
            .map_err(|e| BackendError::Backend(e.to_string()))?
        {
            out.extend(describe(&d, Direction::Output, &default_out));
        }
        Ok(out)
    }

    fn open_output_boxed(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        mut callback: OutputCallback,
    ) -> Result<Stream, BackendError> {
        spawn_stream(device.cloned(), Direction::Output, config, move |info| {
            Box::new(move |dev, cfg, err_tx| {
                dev.build_output_stream(
                    cfg,
                    move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        let mut info = info;
                        if info.period_frames == 0 {
                            info.period_frames =
                                (data.len() / info.channels.max(1) as usize) as u32;
                        }
                        callback(data, info)
                    },
                    move |e| {
                        let _ = err_tx.send(map_error(e));
                    },
                    None,
                )
            })
        })
    }

    fn open_input_boxed(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        mut callback: InputCallback,
    ) -> Result<Stream, BackendError> {
        spawn_stream(device.cloned(), Direction::Input, config, move |info| {
            // cpal hands out `&[f32]`; copy into scratch so the shared
            // callback signature (`&mut [f32]`) holds. The scratch grows
            // once to the largest callback and is then reused.
            let mut scratch: Vec<f32> = Vec::with_capacity(8192);
            Box::new(move |dev, cfg, err_tx| {
                dev.build_input_stream(
                    cfg,
                    move |data: &[f32], _: &cpal::InputCallbackInfo| {
                        scratch.clear();
                        scratch.extend_from_slice(data);
                        let mut info = info;
                        if info.period_frames == 0 {
                            info.period_frames =
                                (data.len() / info.channels.max(1) as usize) as u32;
                        }
                        callback(&mut scratch, info)
                    },
                    move |e| {
                        let _ = err_tx.send(map_error(e));
                    },
                    None,
                )
            })
        })
    }
}
