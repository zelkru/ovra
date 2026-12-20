//! Device links: lock-free, drift-compensated audio paths between threads
//! that run on independent clocks.
//!
//! A link is a single-producer, single-consumer ring of interleaved stereo
//! frames at the *source* rate. The writer runs in the source's callback; the
//! reader runs in the destination's callback and resamples to the
//! destination rate. A PI controller steers the resampling ratio so the ring
//! fill stays at its target, which absorbs both nominal rate differences and
//! the slow drift between device crystals. Nothing here allocates after
//! construction.

use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use ovra_dsp::StereoResampler;
use rtrb::{Consumer, Producer, RingBuffer};

/// Ring capacity in stereo frames: about 340 ms at 48 kHz.
pub const LINK_CAPACITY: usize = 16_384;

/// Observable state of one link, shared with the interface.
#[derive(Debug, Default)]
pub struct LinkStats {
    /// Frames queued at the last read, smoothed.
    pub fill: AtomicU32,
    /// Target fill in frames.
    pub target: AtomicU32,
    /// Current ratio correction in parts per million.
    pub correction_ppm: AtomicI32,
    /// Input frames the reader needed but the ring did not have.
    pub underruns: AtomicU64,
    /// Frames the writer could not queue because the ring was full.
    pub overflows: AtomicU64,
    /// Frames dropped by emergency trimming.
    pub trimmed: AtomicU64,
    /// Frames per writer callback, as last observed.
    pub source_period: AtomicU32,
}

impl LinkStats {
    /// Current buffering latency contributed by this link, in milliseconds.
    pub fn latency_ms(&self, source_rate: u32) -> f32 {
        self.fill.load(Ordering::Relaxed) as f32 * 1000.0 / source_rate.max(1) as f32
    }
}

/// Creates a link between a source at `source_rate` and a destination at
/// `target_rate`.
pub fn link(source_rate: u32, target_rate: u32) -> (LinkWriter, LinkReader) {
    let (producer, consumer) = RingBuffer::new(LINK_CAPACITY * 2);
    let stats = Arc::new(LinkStats::default());
    (
        LinkWriter {
            ring: producer,
            stats: stats.clone(),
        },
        LinkReader {
            ring: consumer,
            resampler: StereoResampler::new(source_rate as f64, target_rate as f64),
            controller: DriftController::new(),
            target_rate: target_rate as f64,
            monitor: false,
            started: false,
            stats,
        },
    )
}

/// Wraps a ring filled by an external producer that shares the engine clock
/// (a PipeWire virtual sink). The reader absorbs scheduling jitter with the
/// same fill controller; `source_period` is the expected size of one push.
pub fn reader_from_ring(ring: Consumer<f32>, rate: u32, source_period: u32) -> LinkReader {
    let stats = Arc::new(LinkStats::default());
    stats.source_period.store(source_period, Ordering::Relaxed);
    LinkReader {
        ring,
        resampler: StereoResampler::new(rate as f64, rate as f64),
        controller: DriftController::new(),
        target_rate: rate as f64,
        monitor: false,
        started: false,
        stats,
    }
}

/// The source side of a link.
#[derive(Debug)]
pub struct LinkWriter {
    ring: Producer<f32>,
    stats: Arc<LinkStats>,
}

impl LinkWriter {
    pub fn stats(&self) -> &Arc<LinkStats> {
        &self.stats
    }

    /// Queues `frames` stereo frames produced by `frame(i)`.
    pub fn write(&mut self, frames: usize, mut frame: impl FnMut(usize) -> (f32, f32)) {
        self.stats
            .source_period
            .store(frames as u32, Ordering::Relaxed);
        let n = (self.ring.slots() / 2).min(frames);
        if let Ok(mut chunk) = self.ring.write_chunk(n * 2) {
            let (a, b) = chunk.as_mut_slices();
            for (i, pair) in a
                .chunks_exact_mut(2)
                .chain(b.chunks_exact_mut(2))
                .enumerate()
            {
                let (l, r) = frame(i);
                pair[0] = l;
                pair[1] = r;
            }
            chunk.commit_all();
        }
        if n < frames {
            self.stats
                .overflows
                .fetch_add((frames - n) as u64, Ordering::Relaxed);
        }
    }
}

/// The destination side of a link.
#[derive(Debug)]
pub struct LinkReader {
    ring: Consumer<f32>,
    resampler: StereoResampler,
    controller: DriftController,
    target_rate: f64,
    monitor: bool,
    started: bool,
    stats: Arc<LinkStats>,
}

impl LinkReader {
    /// Limit the jitter reserve on live hardware inputs. A missed deadline
    /// restores the full margin for the rest of the session.
    pub(crate) fn enable_monitoring(&mut self) {
        self.monitor = true;
    }

    pub fn stats(&self) -> &Arc<LinkStats> {
        &self.stats
    }

    /// Fills `l` and `r` with resampled audio from the link.
    pub fn read(&mut self, l: &mut [f32], r: &mut [f32]) {
        let frames = l.len().min(r.len());
        let step = self.resampler.base_step();
        let need = frames as f64 * step;
        let source_period = self.stats.source_period.load(Ordering::Relaxed) as f64;
        let fill = (self.ring.slots() / 2) as f64;

        // Writes arrive in packets. Cover the destination read, half a
        // source packet on average, and a scheduling reserve. Limit that
        // reserve to 2 ms on long-period microphone streams.
        let mut margin = 0.5 * need.max(source_period);
        // Near equal cadences can slip a whole packet as crystals drift.
        // Keep the full reserve unless the output wakes substantially faster.
        if self.monitor && source_period >= 1.5 * need {
            margin = margin.min(0.002 * self.target_rate * step);
        }
        let target = need + 0.5 * source_period + margin + 16.0;
        let starting = !self.started;
        if starting {
            if fill < need + source_period.max(1.0) {
                l[..frames].fill(0.0);
                r[..frames].fill(0.0);
                return;
            }
            self.started = true;
        }

        // A large input packet may have arrived just before this read.
        // Keep enough for every read until the next packet, even when the
        // long-term mean target is smaller (e.g. 480 in, 128 out).
        let trim_to = if self.monitor && source_period > need {
            target.max(need + source_period)
        } else {
            target
        };
        if (starting && self.monitor && fill > trim_to) || fill > target * 3.0 + 1024.0 {
            let drop = ((fill - trim_to) as usize) * 2;
            if let Ok(chunk) = self.ring.read_chunk(drop) {
                chunk.commit_all();
            }
            self.stats
                .trimmed
                .fetch_add((drop / 2) as u64, Ordering::Relaxed);
            self.controller.reset();
        }
        let fill = (self.ring.slots() / 2) as f64;

        let correction = self
            .controller
            .update(fill, target, frames as f64 / self.target_rate);
        self.resampler.set_correction(correction);

        // Pull through a chunk sized for this block, then commit only what
        // the resampler consumed.
        let want = ((need * 1.03) as usize + 4).min(self.ring.slots() / 2);
        let mut consumed = 0usize;
        let missing = match self.ring.read_chunk(want * 2) {
            Ok(chunk) => {
                let (a, b) = chunk.as_slices();
                let missing = self
                    .resampler
                    .process(&mut l[..frames], &mut r[..frames], || {
                        let i = consumed * 2;
                        let s = if i < a.len() {
                            Some((a[i], a[i + 1]))
                        } else if i - a.len() < b.len() {
                            let j = i - a.len();
                            Some((b[j], b[j + 1]))
                        } else {
                            None
                        };
                        if s.is_some() {
                            consumed += 1;
                        }
                        s
                    });
                chunk.commit(consumed * 2);
                missing
            }
            Err(_) => self
                .resampler
                .process(&mut l[..frames], &mut r[..frames], || None),
        };
        if missing > 0 {
            self.monitor = false;
            self.stats
                .underruns
                .fetch_add(missing as u64, Ordering::Relaxed);
        }

        self.stats
            .fill
            .store(self.controller.smoothed as u32, Ordering::Relaxed);
        self.stats.target.store(target as u32, Ordering::Relaxed);
        self.stats
            .correction_ppm
            .store((correction * 1e6) as i32, Ordering::Relaxed);
    }
}

/// PI controller that converts ring fill error into a resampling ratio
/// correction.
#[derive(Debug, Clone)]
pub(crate) struct DriftController {
    smoothed: f64,
    integral: f64,
    initialized: bool,
}

/// Fill smoothing time constant, seconds. Removes the sawtooth caused by
/// bursty writes while staying far faster than clock drift.
const SMOOTHING_S: f64 = 0.4;
/// Proportional gain: correction per unit of normalized fill error.
const KP: f64 = 0.002;
/// Integral gain: correction per normalized error-second.
const KI: f64 = 0.0004;
/// Largest correction the controller applies (±0.5%, about 8.6 cents; far
/// above real crystal drift, inaudible as a pitch change during convergence).
const MAX_CORRECTION: f64 = 0.005;

impl DriftController {
    pub(crate) fn new() -> Self {
        Self {
            smoothed: 0.0,
            integral: 0.0,
            initialized: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.initialized = false;
    }

    /// Returns the ratio correction for the current fill level. `dt` is the
    /// time covered by the current block, in seconds.
    pub(crate) fn update(&mut self, fill: f64, target: f64, dt: f64) -> f64 {
        if !self.initialized {
            self.smoothed = fill;
            self.initialized = true;
        }
        let a = 1.0 - (-dt / SMOOTHING_S).exp();
        self.smoothed += (fill - self.smoothed) * a;
        let err = (self.smoothed - target) / target.max(1.0);
        // Anti-windup: integrate only while the output is not saturated.
        let candidate = self.integral + err * dt;
        let out = KP * err + KI * candidate;
        if out.abs() < MAX_CORRECTION {
            self.integral = candidate;
        }
        (KP * err + KI * self.integral).clamp(-MAX_CORRECTION, MAX_CORRECTION)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_input_covers_short_reads_between_large_packets() {
        let (mut w, mut r) = link(48_000, 48_000);
        r.enable_monitoring();
        let (mut l, mut right) = ([0.0; 128], [0.0; 128]);
        for _ in 0..2 {
            w.write(480, |_| (0.25, 0.25));
        }
        for _ in 0..4 {
            r.read(&mut l, &mut right);
            assert!((l[127] - 0.25).abs() < 0.001);
        }
        assert_eq!(r.stats.underruns.load(Ordering::Relaxed), 0);
        assert_eq!(r.stats.trimmed.load(Ordering::Relaxed), 960 - 608);
    }

    #[test]
    fn live_input_limits_startup_backlog_and_recovers_after_a_stall() {
        let (mut w, mut r) = link(48_000, 48_000);
        r.enable_monitoring();
        let (mut l, mut right) = ([0.0; 480], [0.0; 480]);
        w.write(4800, |_| (0.0, 0.0));
        for _ in 0..2 {
            w.write(480, |_| (0.5, -0.5));
        }
        r.read(&mut l, &mut right);
        assert!((l[479] - 0.5).abs() < 0.001);
        assert_eq!(r.stats.fill.load(Ordering::Relaxed), 976);
        assert_eq!(r.stats.trimmed.load(Ordering::Relaxed), 5760 - 976);
        r.read(&mut l, &mut right);
        r.read(&mut l, &mut right);
        assert!(r.stats.underruns.load(Ordering::Relaxed) > 0);
        w.write(480, |_| (0.5, -0.5));
        r.read(&mut l, &mut right);
        assert_eq!(r.stats.target.load(Ordering::Relaxed), 976);
    }

    /// Simulates a writer and a reader on independent clocks and returns the
    /// link statistics after `seconds` of simulated time.
    fn simulate(
        nominal_source: u32,
        source_rate: f64,
        source_period: usize,
        target_rate: f64,
        target_period: usize,
        seconds: f64,
        monitor: bool,
    ) -> Arc<LinkStats> {
        let (mut w, mut r) = link(nominal_source, target_rate.round() as u32);
        if monitor {
            r.enable_monitoring();
        }
        // Nominal rates are what the devices report; `source_rate` carries the
        // simulated crystal error.
        let mut t_src = 0.0;
        let mut t_dst = 0.0;
        let dt_src = source_period as f64 / source_rate;
        let dt_dst = target_period as f64 / target_rate;
        let mut l = vec![0.0; target_period];
        let mut rr = vec![0.0; target_period];
        let mut phase = 0.0_f64;
        let mut warm_underruns = 0;
        while t_dst < seconds {
            if t_src <= t_dst {
                w.write(source_period, |_| {
                    phase += 0.01;
                    (phase.sin() as f32, 0.0)
                });
                t_src += dt_src;
            } else {
                r.read(&mut l, &mut rr);
                t_dst += dt_dst;
                if t_dst < 5.0 {
                    warm_underruns = r.stats().underruns.load(Ordering::Relaxed);
                }
            }
        }
        let s = r.stats().clone();
        // Report only underruns after warm-up.
        s.underruns.fetch_sub(warm_underruns, Ordering::Relaxed);
        s
    }

    fn assert_converged(s: &LinkStats) {
        let fill = s.fill.load(Ordering::Relaxed) as f64;
        let target = s.target.load(Ordering::Relaxed) as f64;
        assert!(
            (fill - target).abs() < target * 0.15,
            "fill {fill} target {target}"
        );
        assert_eq!(
            s.underruns.load(Ordering::Relaxed),
            0,
            "underruns after warm-up"
        );
        assert_eq!(s.trimmed.load(Ordering::Relaxed), 0, "emergency trims");
    }

    #[test]
    fn microphone_to_short_output_tracks_both_drift_directions() {
        for ratio in [0.9999, 1.0001] {
            let stats = simulate(48_000, 48_000.0 * ratio, 480, 48_000.0, 128, 120.0, true);
            assert_eq!(stats.target.load(Ordering::Relaxed), 480);
            assert_eq!(stats.underruns.load(Ordering::Relaxed), 0);
            assert_eq!(stats.overflows.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn absorbs_fast_source_drift() {
        // Source crystal runs 300 ppm fast.
        let s = simulate(48_000, 48_000.0 * 1.000_3, 480, 48_000.0, 256, 120.0, false);
        assert_converged(&s);
        let ppm = s.correction_ppm.load(Ordering::Relaxed);
        assert!((ppm - 300).abs() < 60, "correction {ppm} ppm");
    }

    #[test]
    fn absorbs_slow_source_drift() {
        let s = simulate(48_000, 48_000.0 * 0.999_8, 441, 48_000.0, 512, 120.0, false);
        assert_converged(&s);
        let ppm = s.correction_ppm.load(Ordering::Relaxed);
        assert!((ppm + 200).abs() < 60, "correction {ppm} ppm");
    }

    #[test]
    fn bridges_44k1_to_48k() {
        let s = simulate(44_100, 44_100.0, 441, 48_000.0, 480, 60.0, false);
        assert_converged(&s);
    }

    #[test]
    fn bridges_48k_to_44k1() {
        let s = simulate(48_000, 48_000.0, 480, 44_100.0, 441, 60.0, false);
        assert_converged(&s);
    }
}
