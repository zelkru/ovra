//! Insert chains: ordered processors on a strip or bus.
//!
//! A chain holds built-in processors (de-esser, limiter) and external
//! processors (hosted plugins) behind one interface. Each slot has bypass and
//! a dry/wet mix. All buffers are allocated when the chain is built.

use ovra_dsp::{DeEsser, DeEsserParams, Limiter, LimiterParams};
use ovra_scene::{InsertProcessor, InsertSlot};

/// A processor supplied from outside the graph, typically a hosted plugin.
///
/// Implementations must be real-time safe in `process`: no allocation,
/// locking, or I/O.
pub trait ExternalProcessor: Send + std::fmt::Debug {
    /// Processes planar stereo audio in place.
    fn process(&mut self, channels: &mut [&mut [f32]; 2]);
    /// Latency the processor adds, in samples.
    fn latency_samples(&self) -> u32 {
        0
    }
    /// Clears internal state (tails, delay lines).
    fn reset(&mut self) {}
    /// Converts the processor back into its concrete type, so the owner can
    /// shut it down properly once a retired graph returns from the audio
    /// thread.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any>;
}

/// Where an insert slot lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SlotOwner {
    Strip(usize),
    Bus(usize),
}

/// Everything a plugin factory needs to instantiate one slot.
#[derive(Debug, Clone, Copy)]
pub struct PluginRequest<'a> {
    pub processor: &'a InsertProcessor,
    pub owner: SlotOwner,
    pub slot: usize,
    pub sample_rate: f32,
    pub max_frames: usize,
}

/// Creates external processors for plugin slots while a graph is built.
/// Returning `None` leaves the slot as a pass-through, flagged unavailable.
pub type PluginFactory<'a> =
    dyn FnMut(&PluginRequest<'_>) -> Option<Box<dyn ExternalProcessor>> + 'a;

#[derive(Debug)]
enum Kind {
    DeEsser(Box<DeEsser<2>>),
    Limiter(Box<Limiter<2>>),
    External(Box<dyn ExternalProcessor>),
    /// A plugin that could not be loaded: audio passes through unchanged.
    Unavailable,
}

#[derive(Debug)]
struct Slot {
    kind: Kind,
    bypass: bool,
    mix: f32,
}

/// The processors of one strip or bus, in order.
#[derive(Debug)]
pub(crate) struct InsertChain {
    slots: Vec<Slot>,
    dry: [Vec<f32>; 2],
}

impl InsertChain {
    pub(crate) fn build(
        slots: &[InsertSlot],
        owner: SlotOwner,
        sample_rate: f32,
        max_frames: usize,
        plugins: &mut PluginFactory<'_>,
    ) -> Self {
        let slots: Vec<Slot> = slots
            .iter()
            .enumerate()
            .map(|(index, s)| {
                let kind = match &s.processor {
                    InsertProcessor::DeEsser {
                        freq,
                        threshold_db,
                        max_reduction_db,
                        wideband,
                    } => Kind::DeEsser(Box::new(DeEsser::new(
                        sample_rate,
                        DeEsserParams {
                            center_hz: *freq,
                            threshold_db: *threshold_db,
                            max_reduction_db: *max_reduction_db,
                            wideband: *wideband,
                            ..DeEsserParams::default()
                        },
                    ))),
                    InsertProcessor::Limiter {
                        ceiling_db,
                        release_ms,
                    } => Kind::Limiter(Box::new(Limiter::new(
                        sample_rate,
                        LimiterParams {
                            ceiling_db: *ceiling_db,
                            release_ms: *release_ms,
                        },
                    ))),
                    p @ InsertProcessor::Plugin { .. } => plugins(&PluginRequest {
                        processor: p,
                        owner,
                        slot: index,
                        sample_rate,
                        max_frames,
                    })
                    .map_or(Kind::Unavailable, Kind::External),
                };
                Slot {
                    kind,
                    bypass: s.bypass,
                    mix: s.mix.clamp(0.0, 1.0),
                }
            })
            .collect();
        let needs_dry = slots.iter().any(|s| s.mix < 1.0);
        let dry_len = if needs_dry { max_frames } else { 0 };
        Self {
            slots,
            dry: [vec![0.0; dry_len], vec![0.0; dry_len]],
        }
    }

    /// Total latency of active slots, in samples.
    pub(crate) fn latency_samples(&self) -> u32 {
        self.slots
            .iter()
            .filter(|s| !s.bypass)
            .map(|s| match &s.kind {
                Kind::DeEsser(_) | Kind::Unavailable => 0,
                Kind::Limiter(l) => l.latency_samples() as u32,
                Kind::External(e) => e.latency_samples(),
            })
            .sum()
    }

    /// Number of plugin slots that could not be instantiated.
    pub(crate) fn unavailable(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| matches!(s.kind, Kind::Unavailable))
            .count()
    }

    /// Removes every external processor, leaving those slots unavailable.
    pub(crate) fn take_external(&mut self, out: &mut Vec<Box<dyn ExternalProcessor>>) {
        for slot in self.slots.iter_mut() {
            if matches!(slot.kind, Kind::External(_)) {
                if let Kind::External(p) = std::mem::replace(&mut slot.kind, Kind::Unavailable) {
                    out.push(p);
                }
            }
        }
    }

    pub(crate) fn process(&mut self, ch: &mut [&mut [f32]; 2]) {
        let frames = ch[0].len();
        for slot in self.slots.iter_mut() {
            if slot.bypass || matches!(slot.kind, Kind::Unavailable) || slot.mix <= 0.0 {
                continue;
            }
            let blend = slot.mix < 1.0 && self.dry[0].len() >= frames;
            if blend {
                self.dry[0][..frames].copy_from_slice(ch[0]);
                self.dry[1][..frames].copy_from_slice(ch[1]);
            }
            match &mut slot.kind {
                Kind::DeEsser(p) => p.process(ch),
                Kind::Limiter(p) => p.process(ch),
                Kind::External(p) => p.process(ch),
                Kind::Unavailable => {}
            }
            if blend {
                let wet = slot.mix;
                let dry = 1.0 - wet;
                for c in 0..2 {
                    for (o, d) in ch[c].iter_mut().zip(&self.dry[c][..frames]) {
                        *o = *o * wet + *d * dry;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct Half;
    impl ExternalProcessor for Half {
        fn process(&mut self, ch: &mut [&mut [f32]; 2]) {
            for c in ch.iter_mut() {
                for s in c.iter_mut() {
                    *s *= 0.5;
                }
            }
        }
        fn latency_samples(&self) -> u32 {
            10
        }
        fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
            self
        }
    }

    fn plugin_slot(mix: f32) -> InsertSlot {
        let mut s = InsertSlot::new(InsertProcessor::Plugin {
            format: ovra_scene::PluginFormat::Clap,
            id: "test.half".into(),
            name: "Half".into(),
            path: "half.clap".into(),
            state: None,
        });
        s.mix = mix;
        s
    }

    fn run(chain: &mut InsertChain, v: f32) -> f32 {
        let mut l = [v; 64];
        let mut r = [v; 64];
        chain.process(&mut [&mut l, &mut r]);
        l[63]
    }

    #[test]
    fn external_processor_runs_with_wet_dry_mix() {
        let mut make = |_: &PluginRequest<'_>| Some(Box::new(Half) as Box<dyn ExternalProcessor>);
        let mut full = InsertChain::build(
            &[plugin_slot(1.0)],
            SlotOwner::Strip(0),
            48_000.0,
            64,
            &mut make,
        );
        assert_eq!(run(&mut full, 1.0), 0.5);
        let mut half = InsertChain::build(
            &[plugin_slot(0.5)],
            SlotOwner::Strip(0),
            48_000.0,
            64,
            &mut make,
        );
        assert_eq!(run(&mut half, 1.0), 0.75);
        assert_eq!(full.latency_samples(), 10);
    }

    #[test]
    fn missing_plugin_passes_audio_and_is_reported() {
        let mut none = |_: &PluginRequest<'_>| None;
        let mut chain = InsertChain::build(
            &[plugin_slot(1.0)],
            SlotOwner::Strip(0),
            48_000.0,
            64,
            &mut none,
        );
        assert_eq!(run(&mut chain, 0.3), 0.3);
        assert_eq!(chain.unavailable(), 1);
    }

    #[test]
    fn bypassed_slot_is_transparent_and_adds_no_latency() {
        let mut make = |_: &PluginRequest<'_>| Some(Box::new(Half) as Box<dyn ExternalProcessor>);
        let mut slot = plugin_slot(1.0);
        slot.bypass = true;
        let mut chain = InsertChain::build(&[slot], SlotOwner::Strip(0), 48_000.0, 64, &mut make);
        assert_eq!(run(&mut chain, 0.8), 0.8);
        assert_eq!(chain.latency_samples(), 0);
    }

    #[test]
    fn builtin_limiter_holds_ceiling() {
        let mut none = |_: &PluginRequest<'_>| None;
        let slot = InsertSlot::new(InsertProcessor::Limiter {
            ceiling_db: -6.0,
            release_ms: 50.0,
        });
        let mut chain = InsertChain::build(&[slot], SlotOwner::Strip(0), 48_000.0, 64, &mut none);
        let ceiling = ovra_dsp::db_to_gain(-6.0) + 1e-4;
        for _ in 0..100 {
            let mut l = [0.9_f32; 64];
            let mut r = [0.9_f32; 64];
            chain.process(&mut [&mut l, &mut r]);
            assert!(l.iter().all(|s| s.abs() <= ceiling));
        }
        assert!(chain.latency_samples() > 0);
    }
}
