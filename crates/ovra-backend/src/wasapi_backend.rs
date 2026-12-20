//! Native WASAPI backend (Windows): event-driven streams on dedicated MMCSS
//! threads, `IAudioClient3` low-latency shared mode, exclusive mode, and
//! per-process loopback capture.
//!
//! All COM objects are created and used on the stream thread, so nothing here
//! needs to be `Send`. Setup errors travel back through a channel before
//! `open_*` returns; later failures arrive through [`Stream::try_error`].

use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use wasapi::{
    AudioCaptureClient, AudioClient, AudioRenderClient, Device, DeviceEnumerator, SampleType,
    StreamMode, TimingMode, WasapiError, WaveFormat,
};

use crate::convert::{self, DeviceFormat};
use crate::mmcss::{MmcssGuard, ShutdownEvent, Woken};
use crate::period::{self, PeriodLimits, SharedPlan};
use crate::{
    Backend, BackendError, BackendKind, DeviceId, DeviceInfo, Direction, InputCallback,
    OutputCallback, ShareMode, Stream, StreamConfig, StreamError, StreamInfo,
};

/// Wait timeout for the device event. Timeouts are not errors (loopback of a
/// silent process produces no events); they only bound shutdown latency, which
/// is handled by the shutdown event anyway.
const WAIT_TIMEOUT_MS: u32 = 500;

/// Native WASAPI backend.
#[derive(Debug, Default, Clone, Copy)]
pub struct WasapiBackend;

impl WasapiBackend {
    /// Creates the backend.
    pub fn new() -> Self {
        Self
    }
}

fn wd(d: Direction) -> wasapi::Direction {
    match d {
        Direction::Input => wasapi::Direction::Capture,
        Direction::Output => wasapi::Direction::Render,
    }
}

fn hresult(e: &WasapiError) -> Option<i32> {
    match e {
        WasapiError::Windows(w) => Some(w.code().0),
        _ => None,
    }
}

fn map_err(e: WasapiError) -> BackendError {
    match hresult(&e) {
        Some(c) if period::exclusive_failure_is_busy(c) => BackendError::DeviceBusy(c as u32),
        Some(c) => BackendError::Backend(format!("{e} (0x{:08X})", c as u32)),
        None => BackendError::Backend(e.to_string()),
    }
}

fn stream_error(e: &WasapiError) -> StreamError {
    match hresult(e) {
        Some(period::E_DEVICE_INVALIDATED) => StreamError::DeviceInvalidated,
        _ => StreamError::Backend(e.to_string()),
    }
}

/// Maps a negotiated wave format to a decodable device format.
fn device_format_of(fmt: &WaveFormat) -> Result<DeviceFormat, BackendError> {
    let sample = fmt
        .get_subformat()
        .map_err(|e| BackendError::Format(e.to_string()))?;
    match (sample, fmt.get_bitspersample()) {
        (SampleType::Float, 32) => Ok(DeviceFormat::F32),
        (SampleType::Int, 16) => Ok(DeviceFormat::I16),
        (SampleType::Int, 24) => Ok(DeviceFormat::I24),
        (SampleType::Int, 32) => Ok(DeviceFormat::I32),
        (s, b) => Err(BackendError::Format(format!("unsupported {s:?} {b} bit"))),
    }
}

fn float_format(rate: u32, channels: u16) -> WaveFormat {
    WaveFormat::new(
        32,
        32,
        SampleType::Float,
        rate as usize,
        channels as usize,
        None,
    )
}

fn enumerator() -> Result<DeviceEnumerator, BackendError> {
    // Ignore S_FALSE / RPC_E_CHANGED_MODE: COM is usable either way.
    let _ = wasapi::initialize_mta();
    DeviceEnumerator::new().map_err(map_err)
}

fn find_device(dir: Direction, id: Option<&DeviceId>) -> Result<Device, BackendError> {
    let en = enumerator()?;
    match id {
        Some(id) => en
            .get_device(id.as_str())
            .map_err(|_| BackendError::DeviceNotFound(id.to_string())),
        None => en.get_default_device(wd(dir)).map_err(map_err),
    }
}

fn describe(device: &Device, dir: Direction, default_id: &Option<String>) -> Option<DeviceInfo> {
    let id = device.get_id().ok()?;
    let name = device
        .get_friendlyname()
        .unwrap_or_else(|_| "<unnamed>".into());
    let client = device.get_iaudioclient().ok();
    let mix = device
        .get_device_format()
        .ok()
        .or_else(|| client.as_ref().and_then(|c| c.get_mixformat().ok()));
    let (rate, channels) = mix
        .as_ref()
        .map(|m| (m.get_samplespersec(), m.get_nchannels()))
        .unwrap_or((48_000, 2));
    let mut min_p = None;
    let mut def_p = None;
    let mut excl_min = None;
    if let Some(c) = &client {
        if let Ok((def, min)) = c.get_device_period() {
            excl_min = Some(period::hns_to_frames(min, rate));
            def_p = Some(period::hns_to_frames(def, rate));
            min_p = def_p;
        }
        if let Some(m) = &mix {
            if let Ok(p) = c.get_shared_mode_engine_period(m) {
                min_p = Some(p.min);
                def_p = Some(p.default);
            }
        }
    }
    Some(DeviceInfo {
        is_default: default_id.as_deref() == Some(id.as_str()),
        id: DeviceId(id),
        name,
        direction: dir,
        channels,
        default_sample_rate: rate,
        min_period_frames: min_p,
        default_period_frames: def_p,
        exclusive_min_period_frames: excl_min,
        backend: BackendKind::Wasapi,
    })
}

/// A client initialized and ready to be started.
struct Opened {
    client: AudioClient,
    fmt: WaveFormat,
    device_format: DeviceFormat,
    info: StreamInfo,
}

fn finish_info(
    client: &AudioClient,
    fmt: &WaveFormat,
    mode: ShareMode,
    fell_back: bool,
    period_hint: Option<u32>,
) -> Result<StreamInfo, BackendError> {
    let rate = fmt.get_samplespersec();
    let buffer_frames = client.get_buffer_size().map_err(map_err)?;
    let period_frames = client
        .get_current_shared_mode_engine_period()
        .ok()
        .filter(|_| mode != ShareMode::Exclusive)
        .map(|(_, p)| p)
        .or(period_hint)
        .unwrap_or(buffer_frames);
    let latency_frames = client
        .get_stream_latency()
        .map(|l| period::hns_to_frames(l, rate))
        .unwrap_or(0);
    Ok(StreamInfo {
        backend: BackendKind::Wasapi,
        sample_rate: rate,
        channels: fmt.get_nchannels(),
        period_frames,
        buffer_frames,
        latency_frames,
        mode,
        fell_back,
    })
}

fn init_classic_shared(
    device: &Device,
    dir: Direction,
    fmt: &WaveFormat,
    autoconvert: bool,
) -> Result<AudioClient, BackendError> {
    let mut client = device.get_iaudioclient().map_err(map_err)?;
    let (default_period, _) = client.get_device_period().map_err(map_err)?;
    let mode = StreamMode::EventsShared {
        autoconvert,
        buffer_duration_hns: default_period,
    };
    client
        .initialize_client(fmt, wd(dir), mode, None)
        .map_err(map_err)?;
    Ok(client)
}

fn open_shared(
    device: &Device,
    dir: Direction,
    cfg: &StreamConfig,
) -> Result<Opened, BackendError> {
    let probe = device.get_iaudioclient().map_err(map_err)?;
    let mix = probe.get_mixformat().map_err(map_err)?;
    let plan = period::plan_shared(cfg, mix.get_samplespersec(), mix.get_nchannels());
    let wants_ll = cfg.mode == ShareMode::SharedLowLatency;

    let mut fell_back = false;
    let mut result: Option<(AudioClient, WaveFormat, ShareMode)> = None;

    if plan == SharedPlan::LowLatencyNative {
        match init_low_latency(device, &mix, cfg.period_frames) {
            Ok(c) => result = Some((c, mix.clone(), ShareMode::SharedLowLatency)),
            Err(code) => {
                if !period::low_latency_should_fall_back(code.unwrap_or(0)) {
                    return Err(BackendError::Backend("device invalidated".into()));
                }
                fell_back = true;
            }
        }
    } else if wants_ll {
        fell_back = true;
    }

    let (client, fmt, mode) = match result {
        Some(r) => r,
        None => {
            let (fmt, auto) = match plan {
                SharedPlan::Autoconvert => (float_format(cfg.sample_rate, cfg.channels), true),
                _ => (mix.clone(), false),
            };
            (
                init_classic_shared(device, dir, &fmt, auto)?,
                fmt,
                ShareMode::Shared,
            )
        }
    };
    let hint = client
        .get_device_period()
        .ok()
        .map(|(d, _)| period::hns_to_frames(d, fmt.get_samplespersec()));
    let info = finish_info(&client, &fmt, mode, fell_back, hint)?;
    let device_format = device_format_of(&fmt)?;
    Ok(Opened {
        client,
        fmt,
        device_format,
        info,
    })
}

/// `IAudioClient3` shared initialization. `Err(code)` carries the HRESULT when known.
fn init_low_latency(
    device: &Device,
    mix: &WaveFormat,
    requested: Option<u32>,
) -> Result<AudioClient, Option<i32>> {
    let mut client = device.get_iaudioclient().map_err(|e| hresult(&e))?;
    let p = client
        .get_shared_mode_engine_period(mix)
        .map_err(|e| hresult(&e))?;
    let frames = period::select_shared_period(
        requested,
        PeriodLimits {
            default: p.default,
            fundamental: p.fundamental,
            min: p.min,
            max: p.max,
        },
    );
    client
        .initialize_shared_audio_stream(mix, TimingMode::Events, frames)
        .map_err(|e| hresult(&e))?;
    Ok(client)
}

fn open_exclusive(
    device: &Device,
    dir: Direction,
    cfg: &StreamConfig,
) -> Result<Opened, BackendError> {
    let client = device.get_iaudioclient().map_err(map_err)?;
    let (_, min_hns) = client.get_device_period().map_err(map_err)?;
    let dev_fmt = device.get_device_format().ok();
    let (dev_rate, dev_ch) = dev_fmt
        .as_ref()
        .map(|f| (f.get_samplespersec(), f.get_nchannels()))
        .unwrap_or((cfg.sample_rate, cfg.channels));

    // Negotiate: first accepted (rate/channels, sample format) pair wins.
    let mut chosen: Option<WaveFormat> = None;
    'outer: for (rate, ch) in period::exclusive_candidates(cfg, dev_rate, dev_ch) {
        for (df, valid) in convert::EXCLUSIVE_PREFERENCE {
            let sample = if df.is_float() {
                SampleType::Float
            } else {
                SampleType::Int
            };
            let candidate = WaveFormat::new(
                df.store_bits(),
                valid as usize,
                sample,
                rate as usize,
                ch as usize,
                None,
            );
            if let Ok(accepted) = client.is_supported_exclusive_with_quirks(&candidate) {
                chosen = Some(accepted);
                break 'outer;
            }
        }
    }
    let fmt = chosen.ok_or_else(|| BackendError::Format("no exclusive format accepted".into()))?;
    let rate = fmt.get_samplespersec();

    let desired = cfg
        .period_frames
        .map(|f| period::frames_to_hns(f, rate))
        .unwrap_or(min_hns);
    let aligned = client
        .calculate_aligned_period_near(desired, Some(128), &fmt)
        .map_err(map_err)?;

    let mut client = client;
    let mode = StreamMode::EventsExclusive {
        period_hns: aligned,
    };
    if let Err(e) = client.initialize_client(&fmt, wd(dir), mode, None) {
        if hresult(&e) == Some(period::E_BUFFER_NOT_ALIGNED) {
            // Documented recovery: take the aligned buffer size from the failed
            // client, then initialize a fresh client with the matching period.
            let frames = client.get_buffer_size().map_err(map_err)?;
            let hns = wasapi::calculate_period_100ns(frames as i64, rate as i64);
            client = device.get_iaudioclient().map_err(map_err)?;
            client
                .initialize_client(
                    &fmt,
                    wd(dir),
                    StreamMode::EventsExclusive { period_hns: hns },
                    None,
                )
                .map_err(map_err)?;
        } else {
            return Err(map_err(e));
        }
    }
    let info = finish_info(&client, &fmt, ShareMode::Exclusive, false, None)?;
    let device_format = device_format_of(&fmt)?;
    Ok(Opened {
        client,
        fmt,
        device_format,
        info,
    })
}

fn open_loopback(pid: u32, tree: bool, cfg: &StreamConfig) -> Result<Opened, BackendError> {
    let _ = wasapi::initialize_mta();
    let fmt = float_format(cfg.sample_rate, cfg.channels);
    let mut client = AudioClient::new_application_loopback_client(pid, tree).map_err(map_err)?;
    client
        .initialize_client(
            &fmt,
            wasapi::Direction::Capture,
            StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: 200_000,
            },
            None,
        )
        .map_err(map_err)?;
    // The virtual client reports no period or buffer size; assume the 10 ms
    // engine cadence.
    let ten_ms = cfg.sample_rate / 100;
    let info = StreamInfo {
        backend: BackendKind::Wasapi,
        sample_rate: cfg.sample_rate,
        channels: cfg.channels,
        period_frames: ten_ms,
        buffer_frames: 0,
        latency_frames: 0,
        mode: ShareMode::Shared,
        fell_back: false,
    };
    Ok(Opened {
        client,
        fmt,
        device_format: DeviceFormat::F32,
        info,
    })
}

enum Source {
    Device {
        dir: Direction,
        id: Option<DeviceId>,
    },
    Process {
        pid: u32,
        tree: bool,
    },
}

enum Role {
    Render(OutputCallback),
    Capture(InputCallback),
}

struct Guard {
    shutdown: Arc<ShutdownEvent>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.shutdown.signal();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn spawn(source: Source, cfg: StreamConfig, role: Role) -> Result<Stream, BackendError> {
    let shutdown =
        Arc::new(ShutdownEvent::new().map_err(|e| BackendError::Backend(e.to_string()))?);
    let (ready_tx, ready_rx) = mpsc::channel::<Result<StreamInfo, BackendError>>();
    let (err_tx, err_rx) = mpsc::channel::<StreamError>();
    let thread_shutdown = Arc::clone(&shutdown);

    let thread = std::thread::Builder::new()
        .name("ovra-wasapi".into())
        .spawn(move || {
            let _mmcss = MmcssGuard::enter();
            let opened = (|| {
                let _ = wasapi::initialize_mta();
                match &source {
                    Source::Process { pid, tree } => open_loopback(*pid, *tree, &cfg),
                    Source::Device { dir, id } => {
                        let device = find_device(*dir, id.as_ref())?;
                        if cfg.mode == ShareMode::Exclusive {
                            open_exclusive(&device, *dir, &cfg)
                        } else {
                            open_shared(&device, *dir, &cfg)
                        }
                    }
                }
            })();
            match opened {
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
                Ok(o) => run(o, role, &thread_shutdown, ready_tx, err_tx),
            }
        })
        .map_err(|e| BackendError::Backend(e.to_string()))?;

    let guard = Guard {
        shutdown,
        thread: Some(thread),
    };
    let info = ready_rx
        .recv()
        .map_err(|_| BackendError::Backend("stream thread terminated".into()))??;
    Ok(Stream::new(info, err_rx, Box::new(guard)))
}

/// WASAPI reports capacity, not how much audio must remain queued.
/// In low-latency mode leave half a period of scheduling headroom, with
/// at least 2 ms on short periods. Other modes keep their full buffer.
fn render_frames(info: StreamInfo, available: usize) -> usize {
    let capacity = info.buffer_frames as usize;
    let period = info.period_frames as usize;
    if info.mode != ShareMode::SharedLowLatency || period == 0 {
        return available;
    }
    let target = period + (period / 2).max(info.sample_rate as usize / 500);
    available.saturating_sub(capacity.saturating_sub(target))
}

/// Everything the loop needs, prepared before `ready` is reported.
fn run(
    o: Opened,
    role: Role,
    shutdown: &ShutdownEvent,
    ready_tx: Sender<Result<StreamInfo, BackendError>>,
    err_tx: Sender<StreamError>,
) {
    let Opened {
        client,
        fmt,
        device_format,
        info,
    } = o;
    let setup = (|| -> Result<_, BackendError> {
        let event = client.set_get_eventhandle().map_err(map_err)?;
        let io = match &role {
            Role::Render(_) => Io::Render(client.get_audiorenderclient().map_err(map_err)?),
            Role::Capture(_) => Io::Capture(client.get_audiocaptureclient().map_err(map_err)?),
        };
        Ok((event, io))
    })();
    let (event, io) = match setup {
        Ok(x) => x,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let channels = info.channels as usize;
    let block = fmt.get_blockalign() as usize;
    let cap_frames = (info.buffer_frames as usize)
        .max(info.period_frames as usize)
        .max(1);
    let mut scratch = vec![0.0f32; cap_frames * channels];
    let mut bytes = vec![0u8; cap_frames * block];

    // Render streams must be primed before start: write silence.
    if let Io::Render(r) = &io {
        let avail = client.get_available_space_in_frames().unwrap_or(0) as usize;
        let n = render_frames(info, avail).min(cap_frames);
        if n > 0 {
            if let Err(e) = r.write_to_device(&bytes[..n * block], None) {
                let _ = ready_tx.send(Err(map_err(e)));
                return;
            }
        }
    }
    if let Err(e) = client.start_stream() {
        let _ = ready_tx.send(Err(map_err(e)));
        return;
    }
    let _ = ready_tx.send(Ok(info));

    let fail = |e: &WasapiError| {
        let _ = err_tx.send(stream_error(e));
    };
    let device_event = event.as_handle();
    let mut role = role;

    loop {
        match shutdown.wait_with(device_event, WAIT_TIMEOUT_MS) {
            Woken::Shutdown => break,
            Woken::Timeout => continue,
            Woken::Device => {}
        }
        match (&io, &mut role) {
            (Io::Render(r), Role::Render(cb)) => {
                let avail = match client.get_available_space_in_frames() {
                    Ok(a) => a as usize,
                    Err(e) => {
                        fail(&e);
                        break;
                    }
                };
                let frames = render_frames(info, avail).min(cap_frames);
                if frames == 0 {
                    continue;
                }
                let samples = &mut scratch[..frames * channels];
                samples.fill(0.0);
                cb(samples, info);
                let out = &mut bytes[..frames * block];
                convert::f32_to_bytes(device_format, samples, out);
                if let Err(e) = r.write_to_device(out, None) {
                    fail(&e);
                    break;
                }
            }
            (Io::Capture(c), Role::Capture(cb)) => {
                if let Err(e) = drain_capture(
                    c,
                    &mut scratch,
                    &mut bytes,
                    block,
                    channels,
                    device_format,
                    cap_frames,
                    cb,
                    info,
                ) {
                    fail(&e);
                    break;
                }
            }
            _ => break,
        }
    }
    // Stopping may fail if the device already vanished; nothing to do then.
    let _ = client.stop_stream();
}

enum Io {
    Render(AudioRenderClient),
    Capture(AudioCaptureClient),
}

/// Reads every pending packet and forwards it to the callback.
#[allow(clippy::too_many_arguments)]
fn drain_capture(
    c: &AudioCaptureClient,
    scratch: &mut Vec<f32>,
    bytes: &mut Vec<u8>,
    block: usize,
    channels: usize,
    format: DeviceFormat,
    cap_frames: usize,
    cb: &mut InputCallback,
    info: StreamInfo,
) -> Result<(), WasapiError> {
    loop {
        let frames = match c.get_next_packet_size()? {
            Some(0) => return Ok(()),
            Some(n) => n as usize,
            // Exclusive mode: the whole buffer is ready.
            None => cap_frames,
        };
        if frames * block > bytes.len() {
            // Rare: a packet larger than the negotiated buffer (loopback).
            bytes.resize(frames * block, 0);
            scratch.resize(frames * channels, 0.0);
        }
        let (got, _) = c.read_from_device(&mut bytes[..frames * block])?;
        let got = got as usize;
        if got == 0 {
            return Ok(());
        }
        let samples = &mut scratch[..got * channels];
        convert::bytes_to_f32(format, &bytes[..got * block], samples);
        cb(samples, info);
        if c.get_next_packet_size()?.is_none() {
            return Ok(());
        }
    }
}

impl Backend for WasapiBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Wasapi
    }

    fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        let en = enumerator()?;
        let mut out = Vec::new();
        for dir in [Direction::Input, Direction::Output] {
            let default_id = en
                .get_default_device(wd(dir))
                .ok()
                .and_then(|d| d.get_id().ok());
            let coll = en.get_device_collection(wd(dir)).map_err(map_err)?;
            for d in &coll {
                if let Some(info) = d.ok().and_then(|d| describe(&d, dir, &default_id)) {
                    out.push(info);
                }
            }
        }
        Ok(out)
    }

    fn open_output_boxed(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        callback: OutputCallback,
    ) -> Result<Stream, BackendError> {
        spawn(
            Source::Device {
                dir: Direction::Output,
                id: device.cloned(),
            },
            config,
            Role::Render(callback),
        )
    }

    fn open_input_boxed(
        &self,
        device: Option<&DeviceId>,
        config: StreamConfig,
        callback: InputCallback,
    ) -> Result<Stream, BackendError> {
        spawn(
            Source::Device {
                dir: Direction::Input,
                id: device.cloned(),
            },
            config,
            Role::Capture(callback),
        )
    }

    fn open_process_loopback_boxed(
        &self,
        pid: u32,
        include_tree: bool,
        config: StreamConfig,
        callback: InputCallback,
    ) -> Result<Stream, BackendError> {
        spawn(
            Source::Process {
                pid,
                tree: include_tree,
            },
            config,
            Role::Capture(callback),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_latency_render_fills_only_to_the_target_padding() {
        let mut info = StreamInfo {
            backend: BackendKind::Wasapi,
            sample_rate: 48_000,
            channels: 2,
            period_frames: 480,
            buffer_frames: 1056,
            latency_frames: 0,
            mode: ShareMode::SharedLowLatency,
            fell_back: false,
        };
        assert_eq!(render_frames(info, 1056), 720);
        assert_eq!(render_frames(info, 816), 480);
        assert_eq!(render_frames(info, 200), 0);
        info.mode = ShareMode::Shared;
        assert_eq!(render_frames(info, 1056), 1056);
        info.mode = ShareMode::Exclusive;
        assert_eq!(render_frames(info, 480), 480);
    }
}
