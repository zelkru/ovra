//! The clock callback: the one place where the mixing graph runs.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use ovra_control::Command;
use ovra_graph::Mixer;
use rtrb::{Consumer, Producer};

use crate::link::{LinkReader, LinkWriter};
use crate::MAX_BLOCK;

/// Counters the engine updates from the audio thread.
#[derive(Debug, Default)]
pub struct EngineStats {
    /// Clock callbacks completed.
    pub callbacks: AtomicU64,
    /// Total input frames that were missing across all links (silence was
    /// substituted). Updated once per callback.
    pub underruns: AtomicU64,
    /// Processing time of the last callback as a fraction of its real-time
    /// budget, in permille (1000 = the callback took exactly its buffer time).
    pub load_permille: AtomicU32,
    /// Highest load seen since start, in permille.
    pub peak_load_permille: AtomicU32,
}

pub(crate) struct InputLink {
    pub strip: usize,
    pub reader: LinkReader,
}

pub(crate) struct OutputLink {
    pub bus: usize,
    pub writer: OutputWriter,
}

/// Where a bus output goes.
pub(crate) enum OutputWriter {
    /// A device on its own clock, through a drift-compensated link.
    Link(LinkWriter),
    /// A virtual node on the engine clock (PipeWire source). Pushes are
    /// skipped while more than `limit` frames are queued, which bounds the
    /// latency the node can accumulate before its consumer starts.
    Ring {
        ring: Producer<f32>,
        limit: usize,
        dropped: Arc<AtomicU64>,
    },
}

impl OutputWriter {
    fn write(&mut self, l: &[f32], r: &[f32]) {
        match self {
            Self::Link(w) => w.write(l.len(), |i| (l[i], r[i])),
            Self::Ring {
                ring,
                limit,
                dropped,
            } => {
                let frames = l.len();
                let capacity = ring.buffer().capacity() / 2;
                let queued = capacity - ring.slots() / 2;
                if queued + frames > *limit {
                    dropped.fetch_add(frames as u64, Ordering::Relaxed);
                    return;
                }
                let Ok(mut chunk) = ring.write_chunk_uninit(frames * 2) else {
                    dropped.fetch_add(frames as u64, Ordering::Relaxed);
                    return;
                };
                let (a, b) = chunk.as_mut_slices();
                for (i, slot) in a.iter_mut().chain(b.iter_mut()).enumerate() {
                    let f = i / 2;
                    slot.write(if i % 2 == 0 { l[f] } else { r[f] });
                }
                // SAFETY: every slot of the chunk was initialized above.
                unsafe { chunk.commit_all() };
            }
        }
    }
}

/// State owned by the clock callback.
pub(crate) struct ClockState {
    pub mixer: Box<Mixer>,
    pub commands: Consumer<Command>,
    /// Replacement graphs built off-thread.
    pub swaps: Consumer<Box<Mixer>>,
    /// Retired graphs, returned for destruction off the audio thread.
    pub graveyard: Producer<Box<Mixer>>,
    pub inputs: Vec<InputLink>,
    pub outputs: Vec<OutputLink>,
    pub clock_bus: usize,
    pub sample_rate: f64,
    pub stats: Arc<EngineStats>,
}

impl ClockState {
    /// Renders one device buffer of interleaved audio with `channels` channels.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let started = Instant::now();
        let channels = channels.max(1);
        if let Ok(next) = self.swaps.pop() {
            let old = std::mem::replace(&mut self.mixer, next);
            if let Err(rtrb::PushError::Full(old)) = self.graveyard.push(old) {
                // The control thread stopped collecting. Leaking is the only
                // real-time safe option; it cannot happen while the engine
                // handle drains the graveyard on every swap.
                std::mem::forget(old);
            }
        }
        while let Ok(cmd) = self.commands.pop() {
            self.mixer.apply(&cmd);
        }
        let total = out.len() / channels;
        let mut done = 0;
        while done < total {
            let frames = (total - done).min(MAX_BLOCK);
            for link in self.inputs.iter_mut() {
                let [l, r] = self.mixer.strip_input(link.strip, frames);
                link.reader.read(l, r);
            }
            self.mixer.process(frames);
            for link in self.outputs.iter_mut() {
                let [l, r] = self.mixer.bus_output(link.bus, frames);
                link.writer.write(l, r);
            }

            let [l, r] = self.mixer.bus_output(self.clock_bus, frames);
            let chunk = &mut out[done * channels..(done + frames) * channels];
            for (i, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                frame[0] = l[i];
                if channels > 1 {
                    frame[1] = r[i];
                    frame[2..].fill(0.0);
                }
            }
            done += frames;
        }

        let underruns: u64 = self
            .inputs
            .iter()
            .map(|l| l.reader.stats().underruns.load(Ordering::Relaxed))
            .sum();
        self.stats.underruns.store(underruns, Ordering::Relaxed);
        self.stats.callbacks.fetch_add(1, Ordering::Relaxed);
        if total > 0 {
            let budget = total as f64 / self.sample_rate;
            let load = (started.elapsed().as_secs_f64() / budget * 1000.0) as u32;
            self.stats.load_permille.store(load, Ordering::Relaxed);
            self.stats
                .peak_load_permille
                .fetch_max(load, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::link;
    use ovra_control::{BusIndex, Command};
    use ovra_scene::Scene;

    #[cfg(debug_assertions)]
    #[global_allocator]
    static ALLOC: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

    const SR: u32 = 48_000;

    struct Rig {
        clock: ClockState,
        mic: LinkWriter,
        b1: LinkReader,
        cmd: rtrb::Producer<Command>,
        swap: rtrb::Producer<Box<Mixer>>,
        graveyard: rtrb::Consumer<Box<Mixer>>,
    }

    fn state() -> Rig {
        let scene = Scene::default_console();
        let (mixer, _) = Mixer::new(&scene, SR as f32, MAX_BLOCK);
        let (cmd_tx, cmd_rx) = rtrb::RingBuffer::new(64);
        let (swap_tx, swap_rx) = rtrb::RingBuffer::new(4);
        let (grave_tx, grave_rx) = rtrb::RingBuffer::new(4);
        // mic-1 is routed to B1 in the default console; virtual-1 to A1.
        let (mic_w, mic_r) = link(SR, SR);
        let (b1_w, b1_r) = link(SR, SR);
        let clock = ClockState {
            mixer: Box::new(mixer),
            commands: cmd_rx,
            swaps: swap_rx,
            graveyard: grave_tx,
            inputs: vec![InputLink {
                strip: scene.strip_index("mic-1").unwrap(),
                reader: mic_r,
            }],
            outputs: vec![OutputLink {
                bus: scene.bus_index("B1").unwrap(),
                writer: OutputWriter::Link(b1_w),
            }],
            clock_bus: scene.bus_index("A1").unwrap(),
            sample_rate: SR as f64,
            stats: Arc::new(EngineStats::default()),
        };
        Rig {
            clock,
            mic: mic_w,
            b1: b1_r,
            cmd: cmd_tx,
            swap: swap_tx,
            graveyard: grave_rx,
        }
    }

    #[test]
    fn renders_without_allocating_and_routes_through_links() {
        let Rig {
            mut clock,
            mut mic,
            mut b1,
            mut cmd,
            ..
        } = state();
        let mut out = vec![0.0_f32; 256 * 2];
        let mut l = vec![0.0_f32; 256];
        let mut r = vec![0.0_f32; 256];
        cmd.push(Command::SetBusGain {
            bus: BusIndex(0),
            db: -6.0,
        })
        .unwrap();
        for _ in 0..400 {
            mic.write(256, |_| (0.25, 0.25));
            assert_no_alloc::assert_no_alloc(|| clock.render(&mut out, 2));
            b1.read(&mut l, &mut r);
        }
        // The mic reaches B1 at unity through two drift-controlled links.
        assert!((l[255] - 0.25).abs() < 1e-3, "B1 = {}", l[255]);
        // A1 carries no source in this scene.
        assert_eq!(out[510], 0.0);
        assert!(clock.stats.callbacks.load(Ordering::Relaxed) == 400);
        assert!(clock.stats.load_permille.load(Ordering::Relaxed) < 1000);
    }

    #[test]
    fn splits_large_device_buffers_into_graph_blocks() {
        let Rig {
            mut clock, mut mic, ..
        } = state();
        let frames = MAX_BLOCK * 3 + 17;
        let mut out = vec![1.0_f32; frames * 4];
        mic.write(frames * 2, |_| (0.1, 0.1));
        assert_no_alloc::assert_no_alloc(|| clock.render(&mut out, 4));
        // Channels beyond stereo are silenced.
        assert!(out.chunks_exact(4).all(|f| f[2] == 0.0 && f[3] == 0.0));
    }

    #[test]
    fn swaps_graph_between_blocks_and_retires_the_old_one() {
        let Rig {
            mut clock,
            mut mic,
            mut b1,
            mut swap,
            mut graveyard,
            ..
        } = state();
        let mut out = vec![0.0_f32; 512];
        let mut l = vec![0.0_f32; 256];
        let mut r = vec![0.0_f32; 256];
        let mut scene = Scene::default_console();
        let mic_idx = scene.strip_index("mic-1").unwrap();
        scene.strips[mic_idx].gain_db = -6.0206;
        let (next, _) = Mixer::new(&scene, SR as f32, MAX_BLOCK);
        swap.push(Box::new(next)).unwrap();
        for _ in 0..400 {
            mic.write(256, |_| (0.5, 0.5));
            assert_no_alloc::assert_no_alloc(|| clock.render(&mut out, 2));
            b1.read(&mut l, &mut r);
        }
        assert!((l[255] - 0.25).abs() < 1e-3, "B1 = {}", l[255]);
        assert!(graveyard.pop().is_ok(), "old graph returned for disposal");
    }
}
