//! The Ovra mixing graph.
//!
//! [`Mixer`] is built from a [`Scene`] off the audio thread, then moved to the
//! audio thread where it runs one block at a time:
//!
//! 1. The engine writes each strip's input into [`Mixer::strip_input`].
//! 2. [`Mixer::process`] runs every strip chain, sums strips into buses
//!    according to the routing matrix, and runs every bus chain.
//! 3. The engine reads each bus from [`Mixer::bus_output`] and delivers it.
//!
//! Processing is stereo throughout. All buffers are allocated at build time;
//! `process` and `apply` never allocate.

#![forbid(unsafe_code)]

use std::sync::Arc;

mod inserts;
use inserts::InsertChain;
use inserts::SlotOwner as Owner;
pub use inserts::{ExternalProcessor, PluginFactory, PluginRequest, SlotOwner};

use ovra_control::{BusIndex, Command, StripIndex};
use ovra_dsp::{
    db_to_gain, pan_gains, Compressor, CompressorParams, EqBand, FilterKind, Gate, GateParams,
    MeterTap, PanLaw, ParametricEq, SharedMeter, SmoothedValue, EQ_BANDS,
};
use ovra_scene::{CompressorConfig, EqBandConfig, EqConfig, FilterShape, GateConfig, Scene};

/// Fader and mute ramps, in milliseconds. Long enough to be click-free,
/// short enough to feel instant.
const RAMP_MS: f32 = 8.0;

/// Ceiling of the bus safety clipper, just under full scale.
const SAFETY_CEILING: f32 = 0.989; // -0.1 dBFS

/// A stereo buffer stored as one contiguous allocation: `[left | right]`.
#[derive(Debug, Clone)]
struct StereoBuffer {
    data: Vec<f32>,
    capacity: usize,
}

impl StereoBuffer {
    fn new(capacity: usize) -> Self {
        Self {
            data: vec![0.0; capacity * 2],
            capacity,
        }
    }

    fn channels_mut(&mut self, frames: usize) -> [&mut [f32]; 2] {
        let (l, r) = self.data.split_at_mut(self.capacity);
        [&mut l[..frames], &mut r[..frames]]
    }

    fn channels(&self, frames: usize) -> [&[f32]; 2] {
        let (l, r) = self.data.split_at(self.capacity);
        [&l[..frames], &r[..frames]]
    }

    fn clear(&mut self, frames: usize) {
        for ch in self.channels_mut(frames) {
            ch.fill(0.0);
        }
    }
}

fn filter_kind(shape: FilterShape) -> FilterKind {
    match shape {
        FilterShape::Peak => FilterKind::Peak,
        FilterShape::LowShelf => FilterKind::LowShelf,
        FilterShape::HighShelf => FilterKind::HighShelf,
        FilterShape::HighPass => FilterKind::HighPass,
        FilterShape::LowPass => FilterKind::LowPass,
        FilterShape::BandPass => FilterKind::BandPass,
        FilterShape::Notch => FilterKind::Notch,
    }
}

fn eq_band(c: &EqBandConfig) -> EqBand {
    EqBand {
        enabled: c.enabled,
        kind: filter_kind(c.shape),
        freq: c.freq,
        q: c.q,
        gain_db: c.gain_db,
    }
}

fn gate_params(c: &GateConfig) -> GateParams {
    GateParams {
        threshold_db: c.threshold_db,
        range_db: c.range_db,
        attack_ms: c.attack_ms,
        hold_ms: c.hold_ms,
        release_ms: c.release_ms,
        ..GateParams::default()
    }
}

fn compressor_params(c: &CompressorConfig) -> CompressorParams {
    CompressorParams {
        threshold_db: c.threshold_db,
        ratio: c.ratio,
        knee_db: c.knee_db,
        attack_ms: c.attack_ms,
        release_ms: c.release_ms,
        makeup_db: c.makeup_db,
    }
}

fn build_eq(sample_rate: f32, config: &EqConfig) -> ParametricEq<2> {
    let mut eq = ParametricEq::new(sample_rate);
    eq.set_enabled(config.enabled);
    for (i, b) in config.bands.iter().take(EQ_BANDS).enumerate() {
        eq.set_band(i, eq_band(b));
    }
    eq
}

#[derive(Debug)]
struct Strip {
    input: StereoBuffer,
    gate: Gate,
    gate_enabled: bool,
    eq: ParametricEq<2>,
    compressor: Compressor,
    compressor_enabled: bool,
    inserts: InsertChain,
    fader: f32,
    pan: f32,
    mute: bool,
    solo: bool,
    mono: bool,
    routes: u32,
    gain_l: SmoothedValue,
    gain_r: SmoothedValue,
    meter: MeterTap,
}

impl Strip {
    fn target_gains(&self, audible: bool) -> (f32, f32) {
        if !audible {
            return (0.0, 0.0);
        }
        let (l, r) = pan_gains(self.pan, PanLaw::ConstantPower);
        // Constant-power law is normalized so that center is unity gain per
        // side; a centered mono source keeps its level through the strip.
        let norm = core::f32::consts::SQRT_2;
        (self.fader * l * norm, self.fader * r * norm)
    }
}

#[derive(Debug)]
struct Bus {
    mix: StereoBuffer,
    eq: ParametricEq<2>,
    inserts: InsertChain,
    fader: f32,
    mute: bool,
    mono: bool,
    privacy: bool,
    gain: SmoothedValue,
    meter: MeterTap,
}

/// Options for [`Mixer::build`].
#[derive(Default)]
pub struct BuildOptions<'a, 'f> {
    /// Keep privacy buses that the scene holds open (used when replacing a
    /// running graph, where the user already opened them deliberately).
    pub keep_open_privacy_buses: bool,
    /// Instantiates plugin slots.
    pub plugins: Option<&'a mut PluginFactory<'f>>,
}

impl std::fmt::Debug for BuildOptions<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuildOptions")
            .field("keep_open_privacy_buses", &self.keep_open_privacy_buses)
            .field("plugins", &self.plugins.is_some())
            .finish()
    }
}

/// Read-side handles to every meter, for the user interface.
#[derive(Debug, Clone)]
pub struct MeterBank {
    pub strips: Vec<Arc<SharedMeter>>,
    pub buses: Vec<Arc<SharedMeter>>,
}

/// The real-time mixing graph.
#[derive(Debug)]
pub struct Mixer {
    sample_rate: f32,
    max_frames: usize,
    strips: Vec<Strip>,
    buses: Vec<Bus>,
}

impl Mixer {
    /// Builds a mixer for `scene`. Allocates; call off the audio thread.
    ///
    /// Privacy buses are forced muted regardless of their saved state, and
    /// plugin slots pass audio through. See [`Mixer::build`] for options.
    pub fn new(scene: &Scene, sample_rate: f32, max_frames: usize) -> (Self, MeterBank) {
        Self::build(scene, sample_rate, max_frames, BuildOptions::default())
    }

    /// Builds a mixer with explicit options. Allocates; call off the audio thread.
    pub fn build(
        scene: &Scene,
        sample_rate: f32,
        max_frames: usize,
        mut options: BuildOptions<'_, '_>,
    ) -> (Self, MeterBank) {
        let mut no_plugins = |_: &PluginRequest<'_>| None;
        let plugins: &mut PluginFactory<'_> = match options.plugins.as_mut() {
            Some(f) => &mut **f,
            None => &mut no_plugins,
        };
        let mut bank = MeterBank {
            strips: Vec::with_capacity(scene.strips.len()),
            buses: Vec::with_capacity(scene.buses.len()),
        };

        let buses: Vec<Bus> = scene
            .buses
            .iter()
            .enumerate()
            .map(|(index, b)| {
                let shared = SharedMeter::new();
                bank.buses.push(shared.clone());
                let mute = b.mute || (b.privacy && !options.keep_open_privacy_buses);
                let fader = db_to_gain(b.gain_db);
                Bus {
                    mix: StereoBuffer::new(max_frames),
                    eq: build_eq(sample_rate, &b.eq),
                    inserts: InsertChain::build(
                        &b.inserts,
                        Owner::Bus(index),
                        sample_rate,
                        max_frames,
                        plugins,
                    ),
                    fader,
                    mute,
                    mono: b.mono,
                    privacy: b.privacy,
                    gain: SmoothedValue::new(if mute { 0.0 } else { fader }, sample_rate, RAMP_MS),
                    meter: MeterTap::new(shared, sample_rate),
                }
            })
            .collect();

        let strips: Vec<Strip> = scene
            .strips
            .iter()
            .enumerate()
            .map(|(index, s)| {
                let shared = SharedMeter::new();
                bank.strips.push(shared.clone());
                let routes = s
                    .routes
                    .iter()
                    .filter_map(|r| scene.bus_index(r))
                    .fold(0u32, |m, i| m | (1 << i));
                let mut strip = Strip {
                    input: StereoBuffer::new(max_frames),
                    gate: Gate::new(sample_rate, gate_params(&s.gate)),
                    gate_enabled: s.gate.enabled,
                    eq: build_eq(sample_rate, &s.eq),
                    compressor: Compressor::new(sample_rate, compressor_params(&s.compressor)),
                    compressor_enabled: s.compressor.enabled,
                    inserts: InsertChain::build(
                        &s.inserts,
                        Owner::Strip(index),
                        sample_rate,
                        max_frames,
                        plugins,
                    ),
                    fader: db_to_gain(s.gain_db),
                    pan: s.pan,
                    mute: s.mute,
                    solo: s.solo,
                    mono: s.mono,
                    routes,
                    gain_l: SmoothedValue::new(0.0, sample_rate, RAMP_MS),
                    gain_r: SmoothedValue::new(0.0, sample_rate, RAMP_MS),
                    meter: MeterTap::new(shared, sample_rate),
                };
                // Start at the configured level instead of fading in.
                let (l, r) = strip.target_gains(!strip.mute);
                strip.gain_l.reset(l);
                strip.gain_r.reset(r);
                strip
            })
            .collect();

        let mixer = Self {
            sample_rate,
            max_frames,
            strips,
            buses,
        };
        (mixer, bank)
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn max_frames(&self) -> usize {
        self.max_frames
    }

    pub fn strip_count(&self) -> usize {
        self.strips.len()
    }

    pub fn bus_count(&self) -> usize {
        self.buses.len()
    }

    /// Latency added by the insert chain of a strip, in samples.
    pub fn strip_insert_latency(&self, strip: usize) -> u32 {
        self.strips
            .get(strip)
            .map_or(0, |s| s.inserts.latency_samples())
    }

    /// Latency added by the insert chain of a bus, in samples.
    pub fn bus_insert_latency(&self, bus: usize) -> u32 {
        self.buses
            .get(bus)
            .map_or(0, |b| b.inserts.latency_samples())
    }

    /// Plugin slots across the graph that could not be instantiated.
    /// Removes every hosted plugin processor from the graph so the owner
    /// can shut them down. Call only on a graph that no longer runs.
    pub fn take_external_processors(&mut self) -> Vec<Box<dyn ExternalProcessor>> {
        let mut out = Vec::new();
        for s in self.strips.iter_mut() {
            s.inserts.take_external(&mut out);
        }
        for b in self.buses.iter_mut() {
            b.inserts.take_external(&mut out);
        }
        out
    }

    pub fn unavailable_plugins(&self) -> usize {
        self.strips
            .iter()
            .map(|s| s.inserts.unavailable())
            .sum::<usize>()
            + self
                .buses
                .iter()
                .map(|b| b.inserts.unavailable())
                .sum::<usize>()
    }

    /// Whether the bus is a privacy bus that is currently closed.
    pub fn is_privacy_closed(&self, bus: usize) -> bool {
        self.buses.get(bus).is_some_and(|b| b.privacy && b.mute)
    }

    /// Writable input buffers for one strip, sized to `frames`.
    pub fn strip_input(&mut self, strip: usize, frames: usize) -> [&mut [f32]; 2] {
        self.strips[strip]
            .input
            .channels_mut(frames.min(self.max_frames))
    }

    /// The mixed output of one bus after the last `process` call.
    pub fn bus_output(&self, bus: usize, frames: usize) -> [&[f32]; 2] {
        self.buses[bus].mix.channels(frames.min(self.max_frames))
    }

    /// Applies one control command. Real-time safe.
    pub fn apply(&mut self, command: &Command) {
        match *command {
            Command::SetStripGain { strip, db } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.fader =
                        db_to_gain(db.clamp(ovra_scene::FADER_MIN_DB, ovra_scene::FADER_MAX_DB));
                }
            }
            Command::SetStripPan { strip, pan } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.pan = pan.clamp(-1.0, 1.0);
                }
            }
            Command::SetStripMute { strip, mute } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.mute = mute;
                }
            }
            Command::SetStripSolo { strip, solo } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.solo = solo;
                }
            }
            Command::SetStripMono { strip, mono } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.mono = mono;
                }
            }
            Command::SetRoute {
                strip,
                bus,
                enabled,
            } => {
                if (bus.0 as usize) < self.buses.len() {
                    if let Some(s) = self.strip_mut(strip) {
                        let bit = 1u32 << bus.0;
                        if enabled {
                            s.routes |= bit;
                        } else {
                            s.routes &= !bit;
                        }
                    }
                }
            }
            Command::SetStripGate { strip, gate } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.gate_enabled = gate.enabled;
                    s.gate.set_params(gate_params(&gate));
                }
            }
            Command::SetStripCompressor { strip, compressor } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.compressor_enabled = compressor.enabled;
                    s.compressor.set_params(compressor_params(&compressor));
                }
            }
            Command::SetStripEqEnabled { strip, enabled } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.eq.set_enabled(enabled);
                }
            }
            Command::SetStripEqBand {
                strip,
                band,
                config,
            } => {
                if let Some(s) = self.strip_mut(strip) {
                    s.eq.set_band(band as usize, eq_band(&config));
                }
            }
            Command::SetBusGain { bus, db } => {
                if let Some(b) = self.bus_mut(bus) {
                    b.fader =
                        db_to_gain(db.clamp(ovra_scene::FADER_MIN_DB, ovra_scene::FADER_MAX_DB));
                }
            }
            Command::SetBusMute { bus, mute } => {
                if let Some(b) = self.bus_mut(bus) {
                    b.mute = mute;
                }
            }
            Command::SetBusMono { bus, mono } => {
                if let Some(b) = self.bus_mut(bus) {
                    b.mono = mono;
                }
            }
            Command::SetBusEqEnabled { bus, enabled } => {
                if let Some(b) = self.bus_mut(bus) {
                    b.eq.set_enabled(enabled);
                }
            }
            Command::SetBusEqBand { bus, band, config } => {
                if let Some(b) = self.bus_mut(bus) {
                    b.eq.set_band(band as usize, eq_band(&config));
                }
            }
        }
    }

    fn strip_mut(&mut self, i: StripIndex) -> Option<&mut Strip> {
        self.strips.get_mut(i.0 as usize)
    }

    fn bus_mut(&mut self, i: BusIndex) -> Option<&mut Bus> {
        self.buses.get_mut(i.0 as usize)
    }

    /// Processes one block of `frames` samples. Real-time safe.
    pub fn process(&mut self, frames: usize) {
        let frames = frames.min(self.max_frames);
        let any_solo = self.strips.iter().any(|s| s.solo);

        for bus in self.buses.iter_mut() {
            bus.mix.clear(frames);
        }

        for strip in self.strips.iter_mut() {
            let audible = !strip.mute && (!any_solo || strip.solo);
            let (tl, tr) = strip.target_gains(audible);
            strip.gain_l.set_target(tl);
            strip.gain_r.set_target(tr);

            let mut ch = strip.input.channels_mut(frames);
            if strip.mono {
                let [l, r] = &mut ch;
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    let m = (*a + *b) * 0.5;
                    *a = m;
                    *b = m;
                }
            }
            if strip.gate_enabled {
                strip.gate.process(&mut ch);
            }
            strip.eq.process(&mut ch);
            if strip.compressor_enabled {
                strip.compressor.process(&mut ch);
            }
            strip.inserts.process(&mut ch);
            {
                let [l, r] = &mut ch;
                strip.gain_l.apply(l);
                strip.gain_r.apply(r);
            }

            let [l, r] = strip.input.channels(frames);
            strip.meter.measure(&[l, r]);

            let mut routes = strip.routes;
            while routes != 0 {
                let b = routes.trailing_zeros() as usize;
                routes &= routes - 1;
                if let Some(bus) = self.buses.get_mut(b) {
                    let [bl, br] = bus.mix.channels_mut(frames);
                    for i in 0..frames {
                        bl[i] += l[i];
                        br[i] += r[i];
                    }
                }
            }
        }

        for bus in self.buses.iter_mut() {
            bus.gain.set_target(if bus.mute { 0.0 } else { bus.fader });
            let mut ch = bus.mix.channels_mut(frames);
            if bus.mono {
                let [l, r] = &mut ch;
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    let m = (*a + *b) * 0.5;
                    *a = m;
                    *b = m;
                }
            }
            bus.eq.process(&mut ch);
            bus.inserts.process(&mut ch);
            // One smoother drives both channels so the ramp is identical on
            // left and right; the safety clipper runs in the same pass.
            let [l, r] = &mut ch;
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let g = bus.gain.tick();
                *a = (*a * g).clamp(-SAFETY_CEILING, SAFETY_CEILING);
                *b = (*b * g).clamp(-SAFETY_CEILING, SAFETY_CEILING);
            }
            let [l, r] = bus.mix.channels(frames);
            bus.meter.measure(&[l, r]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovra_scene::{BusConfig, BusKind, StripConfig, StripKind, SCENE_VERSION};

    const SR: f32 = 48_000.0;
    const N: usize = 256;

    fn scene() -> Scene {
        let mut mic = StripConfig::new("mic", "Mic", StripKind::Hardware);
        mic.routes = vec!["A1".into(), "B1".into()];
        let mut sys = StripConfig::new("sys", "System", StripKind::Virtual);
        sys.routes = vec!["A1".into()];
        let mut b2 = BusConfig::new("B2", "Class", BusKind::Virtual);
        b2.privacy = true;
        Scene {
            version: SCENE_VERSION,
            name: "test".into(),
            snapshots: Vec::new(),
            engine: Default::default(),
            strips: vec![mic, sys],
            buses: vec![
                BusConfig::new("A1", "Phones", BusKind::Physical),
                BusConfig::new("B1", "Stream", BusKind::Virtual),
                b2,
            ],
        }
    }

    fn feed(m: &mut Mixer, strip: usize, value: f32) {
        for ch in m.strip_input(strip, N) {
            ch.fill(value);
        }
    }

    fn run(m: &mut Mixer, blocks: usize, mic: f32, sys: f32) {
        for _ in 0..blocks {
            feed(m, 0, mic);
            feed(m, 1, sys);
            m.process(N);
        }
    }

    #[test]
    fn routes_follow_the_matrix() {
        let (mut m, _) = Mixer::new(&scene(), SR, N);
        run(&mut m, 4, 0.1, 0.2);
        let a1 = m.bus_output(0, N)[0][N - 1];
        let b1 = m.bus_output(1, N)[0][N - 1];
        assert!((a1 - 0.3).abs() < 1e-4, "A1 = {a1}");
        assert!((b1 - 0.1).abs() < 1e-4, "B1 = {b1}");
    }

    #[test]
    fn privacy_bus_starts_closed_and_opens_on_command() {
        let mut s = scene();
        s.strips[0].routes.push("B2".into());
        let (mut m, _) = Mixer::new(&s, SR, N);
        assert!(m.is_privacy_closed(2));
        run(&mut m, 4, 0.1, 0.0);
        assert_eq!(m.bus_output(2, N)[0][N - 1], 0.0);

        m.apply(&Command::SetBusMute {
            bus: BusIndex(2),
            mute: false,
        });
        run(&mut m, 8, 0.1, 0.0);
        assert!(!m.is_privacy_closed(2));
        assert!((m.bus_output(2, N)[0][N - 1] - 0.1).abs() < 1e-4);
    }

    #[test]
    fn mute_ramps_to_silence_without_a_step() {
        let (mut m, _) = Mixer::new(&scene(), SR, N);
        run(&mut m, 2, 0.5, 0.0);
        m.apply(&Command::SetStripMute {
            strip: StripIndex(0),
            mute: true,
        });
        feed(&mut m, 0, 0.5);
        feed(&mut m, 1, 0.0);
        m.process(N);
        let out = m.bus_output(1, N)[0];
        // The first sample after muting must not jump straight to zero.
        assert!(out[0] > 0.4);
        run(&mut m, 8, 0.5, 0.0);
        assert!(m.bus_output(1, N)[0][N - 1].abs() < 1e-5);
    }

    #[test]
    fn solo_silences_other_strips() {
        let (mut m, _) = Mixer::new(&scene(), SR, N);
        m.apply(&Command::SetStripSolo {
            strip: StripIndex(1),
            solo: true,
        });
        run(&mut m, 8, 0.1, 0.2);
        assert!((m.bus_output(0, N)[0][N - 1] - 0.2).abs() < 1e-4);
    }

    #[test]
    fn route_toggle_takes_effect() {
        let (mut m, _) = Mixer::new(&scene(), SR, N);
        m.apply(&Command::SetRoute {
            strip: StripIndex(0),
            bus: BusIndex(1),
            enabled: false,
        });
        run(&mut m, 2, 0.1, 0.0);
        assert_eq!(m.bus_output(1, N)[0][N - 1], 0.0);
    }

    #[test]
    fn safety_clipper_bounds_bus_output() {
        let (mut m, _) = Mixer::new(&scene(), SR, N);
        run(&mut m, 4, 0.9, 0.9);
        assert!(m.bus_output(0, N)[0]
            .iter()
            .all(|s| s.abs() <= SAFETY_CEILING));
    }

    #[test]
    fn meters_report_post_fader_levels() {
        let (mut m, bank) = Mixer::new(&scene(), SR, N);
        run(&mut m, 4, 0.25, 0.0);
        assert!((bank.strips[0].read().peak[0] - 0.25).abs() < 1e-4);
        assert_eq!(bank.strips[1].read().peak[0], 0.0);
    }

    #[test]
    fn out_of_range_indices_are_ignored() {
        let (mut m, _) = Mixer::new(&scene(), SR, N);
        m.apply(&Command::SetStripMute {
            strip: StripIndex(99),
            mute: true,
        });
        m.apply(&Command::SetRoute {
            strip: StripIndex(0),
            bus: BusIndex(31),
            enabled: true,
        });
        run(&mut m, 1, 0.1, 0.1);
    }
}
