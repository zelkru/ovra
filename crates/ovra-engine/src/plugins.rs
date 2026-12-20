//! Hosted plugin lifecycle on the control thread.
//!
//! The graph sees a plugin as an [`ExternalProcessor`]. Its control half
//! (parameters, state, shutdown) is not `Send` and stays here, keyed by an
//! instance id the processor carries. When a retired graph comes back from the
//! audio thread its processors are matched with their control halves and shut
//! down in the order the plugin formats require.

use std::collections::HashMap;

use base64::Engine as _;
use ovra_graph::{ExternalProcessor, PluginRequest, SlotOwner};
use ovra_plugin::{
    load_plugin, InsertProcessor as _, PluginControl, PluginDescriptor, PluginFormat,
    PluginProcessor, ProcessConfig,
};
use ovra_scene::{InsertProcessor, Scene};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// The audio half of a hosted plugin, tagged with its instance id.
#[derive(Debug)]
struct Hosted {
    id: u64,
    inner: PluginProcessor,
}

impl ExternalProcessor for Hosted {
    fn process(&mut self, channels: &mut [&mut [f32]; 2]) {
        self.inner.process(channels);
    }

    fn latency_samples(&self) -> u32 {
        self.inner.latency_samples()
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

struct Live {
    control: PluginControl,
    owner: SlotOwner,
    slot: usize,
}

/// Owns the control halves of every plugin running in the engine.
#[derive(Default)]
pub struct PluginHost {
    next_id: u64,
    live: HashMap<u64, Live>,
    errors: Vec<String>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("live", &self.live.len())
            .field("errors", &self.errors)
            .finish()
    }
}

fn descriptor_for(processor: &InsertProcessor) -> Option<(PluginDescriptor, Option<&str>)> {
    let InsertProcessor::Plugin {
        format,
        id,
        name,
        path,
        state,
    } = processor
    else {
        return None;
    };
    let format = match format {
        ovra_scene::PluginFormat::Clap => PluginFormat::Clap,
        ovra_scene::PluginFormat::Vst3 => PluginFormat::Vst3,
    };
    Some((
        PluginDescriptor {
            format,
            id: id.clone(),
            name: name.clone(),
            vendor: String::new(),
            version: String::new(),
            path: path.into(),
            categories: Vec::new(),
            is_effect: true,
            is_instrument: false,
        },
        state.as_deref(),
    ))
}

impl PluginHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of plugin instances currently alive.
    pub fn live(&self) -> usize {
        self.live.len()
    }

    /// Load failures since the last call, as readable messages.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }

    /// Instantiates the plugin a graph slot asks for, restoring its saved
    /// state. Failures are recorded and leave the slot as a pass-through.
    pub fn instantiate(&mut self, req: &PluginRequest<'_>) -> Option<Box<dyn ExternalProcessor>> {
        let (descriptor, state) = descriptor_for(req.processor)?;
        let config = ProcessConfig::new(f64::from(req.sample_rate), req.max_frames as u32);
        let (mut control, inner) = match load_plugin(&descriptor, config) {
            Ok(pair) => pair,
            Err(e) => {
                self.errors.push(format!("{}: {e}", descriptor.name));
                return None;
            }
        };
        if let Some(state) = state {
            let restored = B64
                .decode(state)
                .map_err(|e| e.to_string())
                .and_then(|bytes| control.load_state(&bytes).map_err(|e| e.to_string()));
            if let Err(e) = restored {
                self.errors.push(format!(
                    "{}: saved state not restored: {e}",
                    descriptor.name
                ));
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.live.insert(
            id,
            Live {
                control,
                owner: req.owner,
                slot: req.slot,
            },
        );
        Some(Box::new(Hosted { id, inner }))
    }

    /// The control half of the plugin running in a slot. While a graph swap is
    /// in flight two instances can exist for one slot; the newest wins.
    pub fn control_mut(&mut self, owner: SlotOwner, slot: usize) -> Option<&mut PluginControl> {
        self.live
            .iter_mut()
            .filter(|(_, l)| l.owner == owner && l.slot == slot)
            .max_by_key(|(id, _)| **id)
            .map(|(_, l)| &mut l.control)
    }

    /// Gives every live plugin a chance to service its editor and timers.
    /// Call once per interface frame.
    pub fn for_each_control(&mut self, mut f: impl FnMut(&mut PluginControl)) {
        for live in self.live.values_mut() {
            f(&mut live.control);
        }
    }

    /// Shuts down a processor that came back from the audio thread.
    pub fn release(&mut self, processor: Box<dyn ExternalProcessor>) {
        let Ok(hosted) = processor.into_any().downcast::<Hosted>() else {
            return;
        };
        if let Some(live) = self.live.remove(&hosted.id) {
            live.control.close(hosted.inner);
        }
    }

    /// Writes the current state of every live plugin into the matching slot
    /// of `scene`. The scene must be the one the running graph was built from.
    pub fn capture_states(&mut self, scene: &mut Scene) {
        for live in self.live.values_mut() {
            let slots = match live.owner {
                SlotOwner::Strip(i) => scene.strips.get_mut(i).map(|s| &mut s.inserts),
                SlotOwner::Bus(i) => scene.buses.get_mut(i).map(|b| &mut b.inserts),
            };
            let Some(slot) = slots.and_then(|s| s.get_mut(live.slot)) else {
                continue;
            };
            if let InsertProcessor::Plugin { state, .. } = &mut slot.processor {
                if let Ok(bytes) = live.control.save_state() {
                    *state = Some(B64.encode(bytes));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovra_scene::InsertSlot;

    /// Loads real plugins listed in `OVRA_TEST_PLUGINS` (path list), runs a
    /// burst through each, stores state into a scene, and reloads from it.
    #[test]
    #[ignore = "needs real plugins in OVRA_TEST_PLUGINS"]
    fn real_plugin_roundtrip_through_scene() {
        let paths = std::env::var_os("OVRA_TEST_PLUGINS").expect("OVRA_TEST_PLUGINS");
        for path in std::env::split_paths(&paths) {
            let desc = ovra_plugin::scan::describe_file(&path)
                .expect("describe")
                .into_iter()
                .find(|d| d.is_effect)
                .expect("an effect");
            let format = match desc.format {
                PluginFormat::Clap => ovra_scene::PluginFormat::Clap,
                PluginFormat::Vst3 => ovra_scene::PluginFormat::Vst3,
            };
            let mut scene = Scene::default_console();
            scene.strips[0]
                .inserts
                .push(InsertSlot::new(InsertProcessor::Plugin {
                    format,
                    id: desc.id.clone(),
                    name: desc.name.clone(),
                    path: desc.path.to_string_lossy().into_owned(),
                    state: None,
                }));
            let mut host = PluginHost::new();
            let request = |scene: &Scene| {
                let p = scene.strips[0].inserts[0].processor.clone();
                move |host: &mut PluginHost| {
                    host.instantiate(&PluginRequest {
                        processor: &p,
                        owner: SlotOwner::Strip(0),
                        slot: 0,
                        sample_rate: 48_000.0,
                        max_frames: 256,
                    })
                }
            };
            let mut proc = request(&scene)(&mut host).expect("instantiate");
            let mut tail = 0.0_f32;
            for block in 0..200 {
                let v = if block < 2 { 0.5 } else { 0.0 };
                let mut l = [v; 256];
                let mut r = [v; 256];
                proc.process(&mut [&mut l, &mut r]);
                assert!(l.iter().chain(&r).all(|s| s.is_finite()));
                if block > 20 {
                    tail = tail.max(l.iter().fold(0.0, |m, s| m.max(s.abs())));
                }
            }
            assert!(tail > 1e-4, "{}: no reverb tail", desc.name);
            host.capture_states(&mut scene);
            let InsertProcessor::Plugin { state, .. } = &scene.strips[0].inserts[0].processor
            else {
                unreachable!()
            };
            assert!(state.as_ref().is_some_and(|s| !s.is_empty()));
            host.release(proc);
            assert_eq!(host.live(), 0);

            let again = request(&scene)(&mut host).expect("reload with state");
            assert!(host.take_errors().is_empty(), "state restore failed");
            host.release(again);
            println!("{}: ok, tail peak {tail:.4}", desc.name);
        }
    }
}
