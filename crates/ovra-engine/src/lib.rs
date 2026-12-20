//! The Ovra audio engine.
//!
//! # Topology
//!
//! One output device, the *clock device* (normally the device of bus A1),
//! drives the engine: its callback runs the whole mixing graph. Every other
//! device is attached through a lock-free single-producer, single-consumer
//! ring buffer:
//!
//! ```text
//!  input device ──ring──┐                       ┌──ring──> output device (A2, B1, ...)
//!  input device ──ring──┼──> [clock callback] ──┤
//!  input device ──ring──┘     Mixer::process    └──────> clock device (A1)
//! ```
//!
//! # Real-time contract
//!
//! The clock callback pops commands, reads rings, processes, and writes
//! rings. It never locks, allocates, or blocks. Rings that underrun produce
//! silence; rings that grow beyond the latency budget are trimmed, which
//! bounds latency when device clocks drift. Adaptive resampling replaces
//! trimming in milestone M2 (see `docs/architecture/audio-engine.md`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ovra_control::{Command, Event, COMMAND_QUEUE_CAPACITY};
use ovra_graph::{MeterBank, Mixer};
use ovra_scene::{InputChannels, Scene};
use rtrb::{Consumer, Producer, RingBuffer};

mod devices;
pub use devices::{list_devices, DeviceDirection, DeviceInfo};

/// Largest block the graph processes at once. Device callbacks larger than
/// this are split into several graph blocks.
pub const MAX_BLOCK: usize = 1024;

/// Ring capacity per attached device, in stereo frames.
const RING_FRAMES: usize = MAX_BLOCK * 8;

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

/// Counters the engine updates from the audio thread.
#[derive(Debug, Default)]
pub struct EngineStats {
    /// Clock callbacks completed.
    pub callbacks: AtomicU64,
    /// Input frames replaced by silence because a ring was empty.
    pub underruns: AtomicU64,
    /// Frames dropped to keep drifting inputs within the latency budget.
    pub trimmed: AtomicU64,
}

/// A running engine. Dropping it stops all streams.
pub struct EngineHandle {
    commands: Producer<Command>,
    events: mpsc::Receiver<Event>,
    meters: MeterBank,
    stats: Arc<EngineStats>,
    sample_rate: u32,
    attached: Vec<String>,
    _streams: Vec<cpal::Stream>,
}

impl std::fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHandle")
            .field("sample_rate", &self.sample_rate)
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

    /// Drains pending events without blocking.
    pub fn poll_events(&self) -> Vec<Event> {
        self.events.try_iter().collect()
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

    /// Human-readable description of every device attachment.
    pub fn attachments(&self) -> &[String] {
        &self.attached
    }
}

struct InputLink {
    strip: usize,
    ring: Consumer<f32>,
}

struct OutputLink {
    bus: usize,
    ring: Producer<f32>,
}

/// State owned by the clock callback.
struct ClockState {
    mixer: Mixer,
    commands: Consumer<Command>,
    inputs: Vec<InputLink>,
    outputs: Vec<OutputLink>,
    clock_bus: usize,
    stats: Arc<EngineStats>,
}

impl ClockState {
    fn render(&mut self, out: &mut [f32], channels: usize) {
        while let Ok(cmd) = self.commands.pop() {
            self.mixer.apply(&cmd);
        }
        let total = out.len() / channels.max(1);
        let mut done = 0;
        while done < total {
            let frames = (total - done).min(MAX_BLOCK);
            self.pull_inputs(frames);
            self.mixer.process(frames);
            self.push_outputs(frames);

            let [l, r] = self.mixer.bus_output(self.clock_bus, frames);
            let chunk = &mut out[done * channels..(done + frames) * channels];
            for (i, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                frame[0] = l[i];
                if channels > 1 {
                    frame[1] = r[i];
                    for s in frame.iter_mut().skip(2) {
                        *s = 0.0;
                    }
                }
            }
            done += frames;
        }
        self.stats.callbacks.fetch_add(1, Ordering::Relaxed);
    }

    fn pull_inputs(&mut self, frames: usize) {
        for link in self.inputs.iter_mut() {
            // Keep at most three blocks queued; older audio is dropped so a
            // faster-running input cannot accumulate latency.
            let budget = frames * 2 * 3;
            let excess = link.ring.slots().saturating_sub(budget) & !1;
            if excess > 0 {
                if let Ok(chunk) = link.ring.read_chunk(excess) {
                    chunk.commit_all();
                }
                self.stats
                    .trimmed
                    .fetch_add((excess / 2) as u64, Ordering::Relaxed);
            }

            let available = (link.ring.slots() / 2).min(frames);
            let [l, r] = self.mixer.strip_input(link.strip, frames);
            if let Ok(chunk) = link.ring.read_chunk(available * 2) {
                let (a, b) = chunk.as_slices();
                for (i, pair) in a.chunks_exact(2).chain(b.chunks_exact(2)).enumerate() {
                    l[i] = pair[0];
                    r[i] = pair[1];
                }
                chunk.commit_all();
            }
            if available < frames {
                l[available..].fill(0.0);
                r[available..].fill(0.0);
                self.stats
                    .underruns
                    .fetch_add((frames - available) as u64, Ordering::Relaxed);
            }
        }
    }

    fn push_outputs(&mut self, frames: usize) {
        for link in self.outputs.iter_mut() {
            let [l, r] = self.mixer.bus_output(link.bus, frames);
            let n = (link.ring.slots() / 2).min(frames);
            if let Ok(mut chunk) = link.ring.write_chunk(n * 2) {
                let (a, b) = chunk.as_mut_slices();
                for (i, pair) in a
                    .chunks_exact_mut(2)
                    .chain(b.chunks_exact_mut(2))
                    .enumerate()
                {
                    pair[0] = l[i];
                    pair[1] = r[i];
                }
                chunk.commit_all();
            }
        }
    }
}

fn select_channels(input: InputChannels, channels: usize) -> (usize, usize) {
    let clamp = |c: u16| (c as usize).min(channels.saturating_sub(1));
    match input {
        InputChannels::Mono(c) => (clamp(c), clamp(c)),
        InputChannels::Stereo(a, b) => (clamp(a), clamp(b)),
    }
}

/// Starts the engine for `scene` on the default host.
pub fn start(scene: &Scene) -> Result<EngineHandle, EngineError> {
    scene.validate()?;
    let host = cpal::default_host();
    let (event_tx, events) = mpsc::channel();
    let stats = Arc::new(EngineStats::default());
    let mut attached = Vec::new();
    let mut streams = Vec::new();

    let clock_bus = scene
        .engine
        .clock_bus
        .as_deref()
        .and_then(|id| scene.bus_index(id))
        .unwrap_or(0);

    let clock_device = match scene.buses.get(clock_bus).and_then(|b| b.device.as_ref()) {
        Some(d) => devices::find_output(&host, &d.name)?,
        None => host
            .default_output_device()
            .ok_or(EngineError::NoClockDevice)?,
    };
    let clock_config = clock_device.default_output_config().map_err(device_err)?;
    let sample_rate = devices::rate_of(&clock_config);
    let clock_channels = clock_config.channels() as usize;

    let (mixer, meters) = Mixer::new(scene, sample_rate as f32, MAX_BLOCK);
    let (commands, command_rx) = RingBuffer::new(COMMAND_QUEUE_CAPACITY);

    // Inputs: every strip whose device resolves. The first hardware strip
    // without an explicit device uses the system default input.
    let mut inputs = Vec::new();
    let mut default_input_used = false;
    for (index, strip) in scene.strips.iter().enumerate() {
        let device = match &strip.device {
            Some(d) => devices::find_input(&host, &d.name).ok(),
            None if strip.kind == ovra_scene::StripKind::Hardware && !default_input_used => {
                default_input_used = true;
                host.default_input_device()
            }
            None => None,
        };
        let Some(device) = device else { continue };
        let config = device.default_input_config().map_err(device_err)?;
        let channels = config.channels() as usize;
        let (left, right) = select_channels(strip.input, channels);
        let (mut producer, consumer) = RingBuffer::<f32>::new(RING_FRAMES * 2);
        let tx = event_tx.clone();
        let name = devices::name_of(&device);
        let err_name = name.clone();
        let stream = device
            .build_input_stream(
                config.config(),
                move |data: &[f32], _: &cpal::InputCallbackInfo| {
                    let frames = (data.len() / channels).min(producer.slots() / 2);
                    if let Ok(mut chunk) = producer.write_chunk(frames * 2) {
                        let (a, b) = chunk.as_mut_slices();
                        let src = data.chunks_exact(channels);
                        for (pair, frame) in
                            a.chunks_exact_mut(2).chain(b.chunks_exact_mut(2)).zip(src)
                        {
                            pair[0] = frame[left];
                            pair[1] = frame[right];
                        }
                        chunk.commit_all();
                    }
                },
                move |e| {
                    let _ = tx.send(Event::DeviceLost {
                        device: format!("{err_name}: {e}"),
                    });
                },
                None,
            )
            .map_err(device_err)?;
        let rate = devices::rate_of(&config);
        attached.push(format!(
            "strip {} <- {name} ({channels} ch, {rate} Hz)",
            strip.id
        ));
        if rate != sample_rate {
            let _ = event_tx.send(Event::Rejected {
                reason: format!(
                    "{name} runs at {rate} Hz but the clock runs at {sample_rate} Hz; \
                     set both devices to the same rate until resampling lands"
                ),
            });
        }
        streams.push(stream);
        inputs.push(InputLink {
            strip: index,
            ring: consumer,
        });
    }

    // Outputs other than the clock bus.
    let mut outputs = Vec::new();
    for (index, bus) in scene.buses.iter().enumerate() {
        if index == clock_bus {
            continue;
        }
        let Some(dref) = &bus.device else { continue };
        let device = match devices::find_output(&host, &dref.name) {
            Ok(d) => d,
            Err(e) => {
                let _ = event_tx.send(Event::Rejected {
                    reason: format!("bus {}: {e}", bus.id),
                });
                continue;
            }
        };
        let config = device.default_output_config().map_err(device_err)?;
        let channels = config.channels() as usize;
        let (producer, mut consumer) = RingBuffer::<f32>::new(RING_FRAMES * 2);
        let tx = event_tx.clone();
        let name = devices::name_of(&device);
        let err_name = name.clone();
        let stream = device
            .build_output_stream(
                config.config(),
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let frames = data.len() / channels;
                    // Trim if the clock side ran ahead of this device.
                    let budget = frames * 2 * 3;
                    let excess = consumer.slots().saturating_sub(budget) & !1;
                    if excess > 0 {
                        if let Ok(c) = consumer.read_chunk(excess) {
                            c.commit_all();
                        }
                    }
                    let available = (consumer.slots() / 2).min(frames);
                    let mut written = 0;
                    if let Ok(chunk) = consumer.read_chunk(available * 2) {
                        let (a, b) = chunk.as_slices();
                        for (pair, frame) in a
                            .chunks_exact(2)
                            .chain(b.chunks_exact(2))
                            .zip(data.chunks_exact_mut(channels))
                        {
                            frame[0] = pair[0];
                            if channels > 1 {
                                frame[1] = pair[1];
                            }
                            for s in frame.iter_mut().skip(2) {
                                *s = 0.0;
                            }
                            written += 1;
                        }
                        chunk.commit_all();
                    }
                    data[written * channels..].fill(0.0);
                },
                move |e| {
                    let _ = tx.send(Event::DeviceLost {
                        device: format!("{err_name}: {e}"),
                    });
                },
                None,
            )
            .map_err(device_err)?;
        attached.push(format!("bus {} -> {name} ({channels} ch)", bus.id));
        streams.push(stream);
        outputs.push(OutputLink {
            bus: index,
            ring: producer,
        });
    }

    // The clock stream runs the graph.
    let mut state = ClockState {
        mixer,
        commands: command_rx,
        inputs,
        outputs,
        clock_bus,
        stats: stats.clone(),
    };
    let tx = event_tx.clone();
    let clock_name = devices::name_of(&clock_device);
    let err_name = clock_name.clone();
    let clock_stream = clock_device
        .build_output_stream(
            clock_config.config(),
            move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                state.render(data, clock_channels);
            },
            move |e| {
                let _ = tx.send(Event::DeviceLost {
                    device: format!("{err_name}: {e}"),
                });
            },
            None,
        )
        .map_err(device_err)?;
    attached.insert(
        0,
        format!(
            "clock: bus {} -> {clock_name} ({clock_channels} ch, {sample_rate} Hz)",
            scene.buses.get(clock_bus).map_or("?", |b| b.id.as_str())
        ),
    );

    for s in streams.iter() {
        s.play().map_err(device_err)?;
    }
    clock_stream.play().map_err(device_err)?;
    streams.push(clock_stream);

    let _ = event_tx.send(Event::Started {
        sample_rate,
        buffer_frames: 0,
    });

    Ok(EngineHandle {
        commands,
        events,
        meters,
        stats,
        sample_rate,
        attached,
        _streams: streams,
    })
}
