//! The Ovra audio engine.
//!
//! # Topology
//!
//! One output device, the *clock device* (normally the device of bus A1),
//! drives the engine: its callback runs the whole mixing graph. Every other
//! device is attached through a drift-compensated [`link`]:
//!
//! ```text
//!  input device ──link──┐                       ┌──link──> output device (A2, B1, ...)
//!  input device ──link──┼──> [clock callback] ──┤
//!  input device ──link──┘     Mixer::process    └──────> clock device (A1)
//! ```
//!
//! Links resample from the source rate to the destination rate and steer the
//! ratio with a PI controller on ring fill, so devices at different nominal
//! rates and with independent crystals mix without clicks or growing latency.
//!
//! # Real-time contract
//!
//! Device callbacks never lock, allocate, or block. Debug builds verify this
//! with `assert_no_alloc` around the clock callback when the application
//! installs `assert_no_alloc::AllocDisabler` as its global allocator.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;

use ovra_backend::{BackendExt, ShareMode, Stream, StreamConfig, StreamInfo};
use ovra_control::{Command, Event, COMMAND_QUEUE_CAPACITY};
use ovra_graph::{BuildOptions, ExternalProcessor, MeterBank, Mixer, PluginFactory};
use ovra_scene::{BusKind, InputChannels, LatencyProfile, Scene, StripKind};
use rtrb::{Consumer, Producer, RingBuffer};

mod clock;
mod devices;
pub mod link;
mod plugins;
mod session;

pub use clock::EngineStats;
pub use devices::{is_virtual_cable, list_devices, DeviceDirection, DeviceInfo};
pub use link::LinkStats;
pub use ovra_backend::StreamInfo as DeviceStreamInfo;
pub use ovra_graph::SlotOwner;
pub use ovra_plugin::{ParamInfo, PluginControl};
pub use plugins::PluginHost;
pub use session::{Session, SessionError};

use clock::{ClockState, InputLink, OutputLink, OutputWriter};
use ovra_vdev::{
    device_ring, EngineEnd, VdevError, VirtualDeviceSpec, VirtualDevices, VirtualKind,
};

/// Largest block the graph processes at once. Device callbacks larger than
/// this are split into several graph blocks.
pub const MAX_BLOCK: usize = 1024;

/// Largest device callback a follower output processes in one pass.
const FOLLOWER_SCRATCH: usize = 8192;

/// Ring size of a virtual device, in frames.
const VIRTUAL_RING: usize = 4096;
/// Frames a virtual source may queue before pushes are skipped (about
/// 21 ms at 48 kHz).
const VIRTUAL_QUEUE: usize = 1024;

/// Graph replacements that may be queued for the audio thread.
const SWAP_QUEUE: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("no output device available for the clock bus")]
    NoClockDevice,
    #[error("audio device error: {0}")]
    Device(String),
    #[error("invalid scene: {0}")]
    Scene(#[from] ovra_scene::SceneError),
}

fn device_err(e: impl std::fmt::Display) -> EngineError {
    EngineError::Device(e.to_string())
}

/// Direction of a device link, from the engine's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkRole {
    /// A device feeding a strip.
    Input { strip: usize },
    /// A device fed by a bus (other than the clock bus).
    Output { bus: usize },
}

/// A device attachment and its live statistics.
#[derive(Debug, Clone)]
pub struct LinkInfo {
    pub role: LinkRole,
    pub device: String,
    pub device_rate: u32,
    pub stats: Arc<LinkStats>,
}

/// A running engine. Dropping it stops all streams.
pub struct EngineHandle {
    commands: Producer<Command>,
    swaps: Producer<Box<Mixer>>,
    graveyard: Consumer<Box<Mixer>>,
    events: mpsc::Receiver<Event>,
    event_tx: mpsc::Sender<Event>,
    meters: MeterBank,
    stats: Arc<EngineStats>,
    sample_rate: u32,
    clock_device: String,
    clock_info: StreamInfo,
    links: Vec<LinkInfo>,
    attached: Vec<String>,
    streams: Vec<(String, Stream)>,
    /// Declared after the streams so virtual nodes disappear last.
    _virtual_devices: Option<VirtualDevices>,
}

impl std::fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHandle")
            .field("sample_rate", &self.sample_rate)
            .field("clock_device", &self.clock_device)
            .field("attached", &self.attached)
            .finish_non_exhaustive()
    }
}

impl EngineHandle {
    /// Sends a command to the audio thread. Returns `false` if the queue is
    /// full, which only happens if the audio thread has stalled.
    pub fn send(&mut self, command: Command) -> bool {
        self.commands.push(command).is_ok()
    }

    /// Replaces the running graph with one built from `scene`, without
    /// touching device streams. The scene must have the same strips, buses,
    /// and devices as the one the engine was started with. Privacy buses keep
    /// the state the scene holds. Returns `false` if a previous replacement
    /// is still pending.
    pub fn replace_graph(
        &mut self,
        scene: &Scene,
        plugins: Option<&mut PluginFactory<'_>>,
    ) -> bool {
        let (mixer, meters) = Mixer::build(
            scene,
            self.sample_rate as f32,
            MAX_BLOCK,
            BuildOptions {
                keep_open_privacy_buses: true,
                plugins,
            },
        );
        if self.swaps.push(Box::new(mixer)).is_err() {
            return false;
        }
        self.meters = meters;
        true
    }

    /// Destroys graphs retired by the audio thread, handing each external
    /// processor to `release` first. Call regularly from the control thread.
    pub fn collect_garbage(
        &mut self,
        release: &mut dyn FnMut(Box<dyn ExternalProcessor>),
    ) -> usize {
        let mut retired = 0;
        while let Ok(mut mixer) = self.graveyard.pop() {
            for p in mixer.take_external_processors() {
                release(p);
            }
            retired += 1;
        }
        retired
    }

    /// Stops the engine and returns every external processor to `release`.
    ///
    /// The running graph is first replaced by a plugin-free graph of the same
    /// `scene`, so plugins come back from the audio thread and can be shut
    /// down in order. If the audio thread does not answer within 250 ms (a
    /// stalled device), the remaining processors are dropped with the streams.
    pub fn shutdown(mut self, scene: &Scene, release: &mut dyn FnMut(Box<dyn ExternalProcessor>)) {
        self.collect_garbage(release);
        if self.replace_graph(scene, None) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
            while std::time::Instant::now() < deadline {
                if self.collect_garbage(release) > 0 && self.swaps.slots() == SWAP_QUEUE {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        drop(self);
    }

    /// Drains pending events without blocking, including device failures
    /// reported by the backend since the last call.
    pub fn poll_events(&self) -> Vec<Event> {
        for (name, stream) in &self.streams {
            while let Some(e) = stream.try_error() {
                let _ = self.event_tx.send(Event::DeviceLost {
                    device: format!("{name}: {e}"),
                });
            }
        }
        self.events.try_iter().collect()
    }

    /// Negotiated parameters of the clock device stream.
    pub fn clock_stream(&self) -> StreamInfo {
        self.clock_info
    }

    pub fn meters(&self) -> &MeterBank {
        &self.meters
    }

    pub fn stats(&self) -> &EngineStats {
        &self.stats
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn clock_device(&self) -> &str {
        &self.clock_device
    }

    /// Every device link with live statistics.
    pub fn links(&self) -> &[LinkInfo] {
        &self.links
    }

    /// Human-readable description of every device attachment.
    pub fn attachments(&self) -> &[String] {
        &self.attached
    }
}

fn select_channels(input: InputChannels, channels: usize) -> (usize, usize) {
    let clamp = |c: u16| (c as usize).min(channels.saturating_sub(1));
    match input {
        InputChannels::Mono(c) => (clamp(c), clamp(c)),
        InputChannels::Stereo(a, b) => (clamp(a), clamp(b)),
    }
}

/// Options for [`start_with`].
#[derive(Default)]
pub struct StartOptions<'a, 'f> {
    /// Keep privacy buses that the scene holds open. The session closes
    /// them when it loads a scene, so it can safely pass `true`.
    pub keep_open_privacy_buses: bool,
    /// Instantiates plugin slots.
    pub plugins: Option<&'a mut PluginFactory<'f>>,
}

impl std::fmt::Debug for StartOptions<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartOptions")
            .field("keep_open_privacy_buses", &self.keep_open_privacy_buses)
            .finish_non_exhaustive()
    }
}

/// Starts the engine for `scene` on the default host. Privacy buses start
/// closed and plugin slots pass audio through.
pub fn start(scene: &Scene) -> Result<EngineHandle, EngineError> {
    start_with(scene, StartOptions::default())
}

/// Starts the engine with explicit options.
pub fn start_with(
    scene: &Scene,
    options: StartOptions<'_, '_>,
) -> Result<EngineHandle, EngineError> {
    scene.validate()?;
    let backend = ovra_backend::default_backend();
    let (event_tx, events) = mpsc::channel();
    let stats = Arc::new(EngineStats::default());
    let mut attached = Vec::new();
    let mut streams: Vec<(String, Stream)> = Vec::new();
    let mut links = Vec::new();
    let mode = share_mode(scene.engine.profile);
    let period = (scene.engine.buffer_frames > 0).then_some(scene.engine.buffer_frames);

    let clock_bus = scene
        .engine
        .clock_bus
        .as_deref()
        .and_then(|id| scene.bus_index(id))
        .unwrap_or(0);

    // The clock stream opens first so the graph is built at the rate the
    // device actually negotiated. Its state arrives over a one-slot ring;
    // until then it outputs silence.
    let clock_dev = devices::find(
        backend.as_ref(),
        DeviceDirection::Output,
        scene
            .buses
            .get(clock_bus)
            .and_then(|b| b.device.as_ref())
            .map(|d| d.name.as_str()),
    )
    .map_err(|_| EngineError::NoClockDevice)?;
    let (clock_stream, mut state_tx) = open_retrying(&clock_dev, mode, period, false, |config| {
        let (state_tx, mut state_rx) = RingBuffer::<Box<ClockState>>::new(1);
        let mut state: Option<Box<ClockState>> = None;
        let stream = backend
            .open_output(
                Some(&clock_dev.id),
                config,
                move |buf: &mut [f32], info: StreamInfo| {
                    if state.is_none() {
                        state = state_rx.pop().ok();
                    }
                    if let Some(s) = state.as_mut() {
                        #[cfg(debug_assertions)]
                        assert_no_alloc::assert_no_alloc(|| s.render(buf, info.channels as usize));
                        #[cfg(not(debug_assertions))]
                        s.render(buf, info.channels as usize);
                    }
                },
            )
            .map_err(device_err)?;
        Ok((stream, state_tx))
    })?;
    let clock_info = clock_stream.info();
    let sample_rate = clock_info.sample_rate;
    let clock_name = clock_dev.name.clone();

    let (mixer, meters) = Mixer::build(
        scene,
        sample_rate as f32,
        MAX_BLOCK,
        BuildOptions {
            keep_open_privacy_buses: options.keep_open_privacy_buses,
            plugins: options.plugins,
        },
    );
    let (commands, command_rx) = RingBuffer::new(COMMAND_QUEUE_CAPACITY);
    let (swaps, swap_rx) = RingBuffer::new(SWAP_QUEUE);
    let (graveyard_tx, graveyard) = RingBuffer::new(16);

    // Inputs: every strip whose device resolves. The first hardware strip
    // without an explicit device uses the system default input.
    let mut inputs = Vec::new();
    let first_hardware = scene
        .strips
        .iter()
        .position(|s| s.kind == StripKind::Hardware);
    for (index, strip) in scene.strips.iter().enumerate() {
        let query = match &strip.device {
            Some(d) => Some(d.name.as_str()),
            None if Some(index) == first_hardware => None,
            None => continue,
        };
        let dev = match devices::find(backend.as_ref(), DeviceDirection::Input, query) {
            Ok(d) => d,
            Err(e) => {
                let _ = event_tx.send(Event::Rejected {
                    reason: format!("strip {}: {e}", strip.id),
                });
                continue;
            }
        };
        let input = strip.input;
        let opened = open_retrying(&dev, mode, period, true, |config| {
            let (mut writer, mut reader) = link::link(config.sample_rate, sample_rate);
            if mode != ShareMode::Shared && strip.kind == StripKind::Hardware {
                reader.enable_monitoring();
            }
            let stats = writer.stats().clone();
            let stream = backend
                .open_input(Some(&dev.id), config, move |data: &mut [f32], info| {
                    let channels = info.channels.max(1) as usize;
                    let (left, right) = select_channels(input, channels);
                    let frames = data.len() / channels;
                    writer.write(frames, |i| {
                        let f = &data[i * channels..];
                        (f[left], f[right])
                    });
                })
                .map_err(device_err)?;
            Ok((stream, (reader, stats)))
        });
        let (stream, (reader, link_stats)) = match opened {
            Ok(v) => v,
            Err(e) => {
                let _ = event_tx.send(Event::Rejected {
                    reason: format!("strip {}: {e}", strip.id),
                });
                continue;
            }
        };
        let info = stream.info();
        links.push(LinkInfo {
            role: LinkRole::Input { strip: index },
            device: dev.name.clone(),
            device_rate: info.sample_rate,
            stats: link_stats,
        });
        attached.push(format!(
            "strip {} <- {}",
            strip.id,
            describe(&dev.name, &info)
        ));
        streams.push((dev.name.clone(), stream));
        inputs.push(InputLink {
            strip: index,
            reader,
        });
    }

    // Outputs other than the clock bus.
    let mut outputs = Vec::new();
    for (index, bus) in scene.buses.iter().enumerate() {
        if index == clock_bus {
            continue;
        }
        let Some(dref) = &bus.device else { continue };
        let dev = match devices::find(backend.as_ref(), DeviceDirection::Output, Some(&dref.name)) {
            Ok(d) => d,
            Err(e) => {
                let _ = event_tx.send(Event::Rejected {
                    reason: format!("bus {}: {e}", bus.id),
                });
                continue;
            }
        };
        let opened = open_retrying(&dev, mode, period, true, |config| {
            let (writer, mut reader) = link::link(sample_rate, config.sample_rate);
            let stats = reader.stats().clone();
            let mut scratch_l = vec![0.0_f32; FOLLOWER_SCRATCH];
            let mut scratch_r = vec![0.0_f32; FOLLOWER_SCRATCH];
            let stream = backend
                .open_output(
                    Some(&dev.id),
                    config,
                    move |data: &mut [f32], info: StreamInfo| {
                        let channels = info.channels.max(1) as usize;
                        for chunk in data.chunks_mut(FOLLOWER_SCRATCH * channels) {
                            let frames = chunk.len() / channels;
                            let (l, r) = (&mut scratch_l[..frames], &mut scratch_r[..frames]);
                            reader.read(l, r);
                            for (i, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                                frame[0] = l[i];
                                if channels > 1 {
                                    frame[1] = r[i];
                                }
                            }
                        }
                    },
                )
                .map_err(device_err)?;
            Ok((stream, (writer, stats)))
        });
        let (stream, (writer, link_stats)) = match opened {
            Ok(v) => v,
            Err(e) => {
                let _ = event_tx.send(Event::Rejected {
                    reason: format!("bus {}: {e}", bus.id),
                });
                continue;
            }
        };
        let info = stream.info();
        links.push(LinkInfo {
            role: LinkRole::Output { bus: index },
            device: dev.name.clone(),
            device_rate: info.sample_rate,
            stats: link_stats,
        });
        attached.push(format!("bus {} -> {}", bus.id, describe(&dev.name, &info)));
        streams.push((dev.name.clone(), stream));
        outputs.push(OutputLink {
            bus: index,
            writer: OutputWriter::Link(writer),
        });
    }

    // Virtual devices served by Ovra itself (PipeWire on Linux). Virtual
    // strips without a device become sinks applications play into; virtual
    // buses without a device become sources applications record from. A
    // closed privacy bus is not created at all, so no application can open it.
    let mut virtual_devices = None;
    let wants_virtual = scene
        .strips
        .iter()
        .any(|s| s.kind == StripKind::Virtual && s.device.is_none())
        || scene
            .buses
            .iter()
            .any(|b| b.kind == BusKind::Virtual && b.device.is_none());
    if wants_virtual {
        match VirtualDevices::new() {
            Ok(mut vdev) => {
                for (index, strip) in scene.strips.iter().enumerate() {
                    if strip.kind != StripKind::Virtual || strip.device.is_some() {
                        continue;
                    }
                    let spec = VirtualDeviceSpec {
                        sample_rate,
                        ..VirtualDeviceSpec::stereo(
                            &strip.id.to_lowercase(),
                            &format!("Ovra {}", strip.name),
                            VirtualKind::Sink,
                        )
                    };
                    let period = spec.latency_frames;
                    let (port, end) = device_ring(VirtualKind::Sink, VIRTUAL_RING);
                    let EngineEnd::SinkReader(ring) = end else {
                        continue;
                    };
                    match vdev.create(spec, port) {
                        Ok(_) => {
                            let reader = link::reader_from_ring(ring, sample_rate, period);
                            links.push(LinkInfo {
                                role: LinkRole::Input { strip: index },
                                device: format!("Ovra {}", strip.name),
                                device_rate: sample_rate,
                                stats: reader.stats().clone(),
                            });
                            attached.push(format!(
                                "strip {} <- virtual sink \"Ovra {}\"",
                                strip.id, strip.name
                            ));
                            inputs.push(InputLink {
                                strip: index,
                                reader,
                            });
                        }
                        Err(e) => {
                            let _ = event_tx.send(Event::Rejected {
                                reason: format!("strip {}: virtual device: {e}", strip.id),
                            });
                        }
                    }
                }
                for (index, bus) in scene.buses.iter().enumerate() {
                    if bus.kind != BusKind::Virtual || bus.device.is_some() || index == clock_bus {
                        continue;
                    }
                    if bus.privacy && bus.mute {
                        attached.push(format!("bus {} closed (privacy)", bus.id));
                        continue;
                    }
                    let spec = VirtualDeviceSpec {
                        sample_rate,
                        ..VirtualDeviceSpec::stereo(
                            &bus.id.to_lowercase(),
                            &format!("Ovra {}", bus.name),
                            VirtualKind::Source,
                        )
                    };
                    let (port, end) = device_ring(VirtualKind::Source, VIRTUAL_RING);
                    let EngineEnd::SourceWriter(ring) = end else {
                        continue;
                    };
                    match vdev.create(spec, port) {
                        Ok(_) => {
                            attached.push(format!(
                                "bus {} -> virtual source \"Ovra {}\"",
                                bus.id, bus.name
                            ));
                            outputs.push(OutputLink {
                                bus: index,
                                writer: OutputWriter::Ring {
                                    ring,
                                    limit: VIRTUAL_QUEUE,
                                    dropped: Arc::new(Default::default()),
                                },
                            });
                        }
                        Err(e) => {
                            let _ = event_tx.send(Event::Rejected {
                                reason: format!("bus {}: virtual device: {e}", bus.id),
                            });
                        }
                    }
                }
                virtual_devices = Some(vdev);
            }
            Err(VdevError::Unsupported) => {}
            Err(e) => {
                let _ = event_tx.send(Event::Rejected {
                    reason: format!("virtual devices unavailable: {e}"),
                });
            }
        }
    }

    // Hand the graph to the clock stream.
    let state = Box::new(ClockState {
        mixer: Box::new(mixer),
        commands: command_rx,
        swaps: swap_rx,
        graveyard: graveyard_tx,
        inputs,
        outputs,
        clock_bus,
        sample_rate: sample_rate as f64,
        stats: stats.clone(),
    });
    if state_tx.push(state).is_err() {
        return Err(EngineError::Device(
            "clock stream rejected its state".into(),
        ));
    }
    attached.insert(
        0,
        format!(
            "clock: bus {} -> {}",
            scene.buses.get(clock_bus).map_or("?", |b| b.id.as_str()),
            describe(&clock_name, &clock_info)
        ),
    );
    streams.push((clock_name.clone(), clock_stream));

    let _ = event_tx.send(Event::Started {
        sample_rate,
        buffer_frames: clock_info.period_frames,
    });
    stats.callbacks.store(0, Ordering::Relaxed);

    Ok(EngineHandle {
        commands,
        swaps,
        graveyard,
        events,
        event_tx,
        meters,
        stats,
        sample_rate,
        clock_device: clock_name,
        clock_info,
        links,
        attached,
        streams,
        _virtual_devices: virtual_devices,
    })
}

fn share_mode(profile: LatencyProfile) -> ShareMode {
    match profile {
        LatencyProfile::Safe => ShareMode::Shared,
        LatencyProfile::Balanced => ShareMode::SharedLowLatency,
        LatencyProfile::Performance => ShareMode::Exclusive,
    }
}

fn stream_config(
    dev: &ovra_backend::DeviceInfo,
    mode: ShareMode,
    period: Option<u32>,
) -> StreamConfig {
    StreamConfig {
        sample_rate: dev.default_sample_rate,
        channels: dev.channels.max(1),
        period_frames: period,
        mode,
    }
}

/// Opens a stream through `open`, which builds the callback and whatever the
/// caller keeps from it (link ends, state rings) for a given configuration.
///
/// - In exclusive mode a device held by another application is retried in
///   shared low-latency mode, so one busy device never stops the console.
/// - With `match_rate`, a stream that negotiated a different rate than
///   requested is reopened once at that rate, so links resample correctly.
fn open_retrying<T>(
    dev: &ovra_backend::DeviceInfo,
    mode: ShareMode,
    period: Option<u32>,
    match_rate: bool,
    mut open: impl FnMut(StreamConfig) -> Result<(Stream, T), EngineError>,
) -> Result<(Stream, T), EngineError> {
    let mut config = stream_config(dev, mode, period);
    let (stream, extra) = match open(config) {
        Ok(v) => v,
        Err(_) if mode == ShareMode::Exclusive => {
            config.mode = ShareMode::SharedLowLatency;
            open(config)?
        }
        Err(e) => return Err(e),
    };
    let actual = stream.info().sample_rate;
    if !match_rate || actual == config.sample_rate {
        return Ok((stream, extra));
    }
    drop(stream);
    open(StreamConfig {
        sample_rate: actual,
        ..config
    })
}

fn describe(name: &str, info: &StreamInfo) -> String {
    format!(
        "{name} ({} ch, {} Hz, {:.2} ms, {:?}{})",
        info.channels,
        info.sample_rate,
        info.period_ms(),
        info.mode,
        if info.fell_back { ", fell back" } else { "" }
    )
}
