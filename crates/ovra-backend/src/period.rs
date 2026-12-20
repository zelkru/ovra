//! Pure period, format and fallback decisions (no OS calls, fully testable).

use crate::{ShareMode, StreamConfig};

/// `AUDCLNT_E_DEVICE_INVALIDATED`.
pub const E_DEVICE_INVALIDATED: i32 = 0x8889_0004_u32 as i32;
/// `AUDCLNT_E_UNSUPPORTED_FORMAT`.
pub const E_UNSUPPORTED_FORMAT: i32 = 0x8889_0008_u32 as i32;
/// `AUDCLNT_E_DEVICE_IN_USE`.
pub const E_DEVICE_IN_USE: i32 = 0x8889_000A_u32 as i32;
/// `AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED`.
pub const E_EXCLUSIVE_NOT_ALLOWED: i32 = 0x8889_000E_u32 as i32;
/// `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`.
pub const E_BUFFER_NOT_ALIGNED: i32 = 0x8889_0019_u32 as i32;
/// `AUDCLNT_E_ENGINE_PERIODICITY_LOCKED`.
pub const E_ENGINE_PERIODICITY_LOCKED: i32 = 0x8889_0028_u32 as i32;

/// Converts a duration in 100 ns units to frames (rounded to nearest).
pub fn hns_to_frames(hns: i64, rate: u32) -> u32 {
    ((hns.max(0) as i128 * rate as i128 + 5_000_000) / 10_000_000) as u32
}

/// Converts frames to a duration in 100 ns units (rounded to nearest).
pub fn frames_to_hns(frames: u32, rate: u32) -> i64 {
    if rate == 0 {
        return 0;
    }
    ((frames as i128 * 10_000_000 + rate as i128 / 2) / rate as i128) as i64
}

/// Engine period limits reported by `IAudioClient3`, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeriodLimits {
    /// Default period.
    pub default: u32,
    /// Periods must be a multiple of this.
    pub fundamental: u32,
    /// Smallest period.
    pub min: u32,
    /// Largest period.
    pub max: u32,
}

/// Picks a shared-mode period: the request (or the minimum when `None`),
/// clamped to `[min, max]` and rounded up to a multiple of `fundamental`
/// (rounded down instead if that would exceed `max`).
pub fn select_shared_period(requested: Option<u32>, l: PeriodLimits) -> u32 {
    let (lo, hi) = (l.min.min(l.max), l.max.max(l.min));
    let target = requested.unwrap_or(lo).clamp(lo, hi);
    let step = l.fundamental.max(1);
    let up = target.div_ceil(step) * step;
    if up <= hi {
        up
    } else {
        ((target / step) * step).max(lo)
    }
}

/// Rounds a frame count up to the next multiple of `align_frames` (>= 1).
pub fn align_up(frames: u32, align_frames: u32) -> u32 {
    let a = align_frames.max(1);
    frames.div_ceil(a) * a
}

/// How a shared stream will be set up for a request against the engine mix format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedPlan {
    /// Use the mix format with `IAudioClient3` at a small period.
    LowLatencyNative,
    /// Use classic shared mode with the engine converting to the requested
    /// rate and channels (adds engine resampling and the default period).
    Autoconvert,
    /// Use classic shared mode with the mix format.
    PlainShared,
}

/// Chooses the shared-mode plan.
pub fn plan_shared(cfg: &StreamConfig, mix_rate: u32, mix_channels: u16) -> SharedPlan {
    let matches = cfg.sample_rate == mix_rate && cfg.channels == mix_channels;
    match (cfg.mode, matches) {
        (ShareMode::SharedLowLatency, true) => SharedPlan::LowLatencyNative,
        (_, true) => SharedPlan::PlainShared,
        // A mismatch forces engine conversion, which is only exposed through
        // the classic initialization path.
        (_, false) => SharedPlan::Autoconvert,
    }
}

/// Whether a failed low-latency initialization should retry as classic shared.
/// Everything except a vanished device falls back (locked periodicity,
/// unsupported `IAudioClient3`, format rejections).
pub fn low_latency_should_fall_back(hresult: i32) -> bool {
    hresult != E_DEVICE_INVALIDATED
}

/// Whether an exclusive-mode failure means "retry in shared mode" rather than
/// "report to the caller". Used only when the caller opts into fallback.
pub fn exclusive_failure_is_busy(hresult: i32) -> bool {
    hresult == E_DEVICE_IN_USE || hresult == E_EXCLUSIVE_NOT_ALLOWED
}

/// Candidate `(rate, channels)` pairs for exclusive negotiation: the request
/// first, then the device default, then common studio rates. Deduplicated.
pub fn exclusive_candidates(
    cfg: &StreamConfig,
    device_rate: u32,
    device_channels: u16,
) -> Vec<(u32, u16)> {
    let mut out: Vec<(u32, u16)> = Vec::new();
    let mut push = |c: (u32, u16)| {
        if c.0 > 0 && c.1 > 0 && !out.contains(&c) {
            out.push(c);
        }
    };
    push((cfg.sample_rate, cfg.channels));
    push((device_rate, cfg.channels));
    push((cfg.sample_rate, device_channels));
    push((device_rate, device_channels));
    for r in [48_000, 44_100, 96_000] {
        push((r, cfg.channels));
        push((r, device_channels));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const L: PeriodLimits = PeriodLimits {
        default: 480,
        fundamental: 32,
        min: 128,
        max: 480,
    };

    #[test]
    fn hns_frames_roundtrip() {
        assert_eq!(hns_to_frames(100_000, 48_000), 480);
        assert_eq!(frames_to_hns(480, 48_000), 100_000);
        assert_eq!(frames_to_hns(128, 48_000), 26_667);
        assert_eq!(hns_to_frames(-5, 48_000), 0);
        assert_eq!(frames_to_hns(1, 0), 0);
    }

    #[test]
    fn shared_period_selection() {
        assert_eq!(select_shared_period(None, L), 128);
        assert_eq!(select_shared_period(Some(100), L), 128);
        assert_eq!(select_shared_period(Some(129), L), 160);
        assert_eq!(select_shared_period(Some(9999), L), 480);
        // Rounding up would exceed max: round down to a multiple.
        let l = PeriodLimits { max: 470, ..L };
        assert_eq!(select_shared_period(Some(470), l), 448);
        // Degenerate fundamental of zero.
        let l = PeriodLimits {
            fundamental: 0,
            ..L
        };
        assert_eq!(select_shared_period(Some(300), l), 300);
    }

    #[test]
    fn alignment() {
        assert_eq!(align_up(100, 32), 128);
        assert_eq!(align_up(128, 32), 128);
        assert_eq!(align_up(5, 0), 5);
    }

    #[test]
    fn plans() {
        let mut c = StreamConfig {
            mode: ShareMode::SharedLowLatency,
            ..Default::default()
        };
        assert_eq!(plan_shared(&c, 48_000, 2), SharedPlan::LowLatencyNative);
        assert_eq!(plan_shared(&c, 44_100, 2), SharedPlan::Autoconvert);
        assert_eq!(plan_shared(&c, 48_000, 6), SharedPlan::Autoconvert);
        c.mode = ShareMode::Shared;
        assert_eq!(plan_shared(&c, 48_000, 2), SharedPlan::PlainShared);
    }

    #[test]
    fn fallback_decisions() {
        assert!(low_latency_should_fall_back(E_ENGINE_PERIODICITY_LOCKED));
        assert!(low_latency_should_fall_back(E_UNSUPPORTED_FORMAT));
        assert!(!low_latency_should_fall_back(E_DEVICE_INVALIDATED));
        assert!(exclusive_failure_is_busy(E_DEVICE_IN_USE));
        assert!(exclusive_failure_is_busy(E_EXCLUSIVE_NOT_ALLOWED));
        assert!(!exclusive_failure_is_busy(E_BUFFER_NOT_ALIGNED));
    }

    #[test]
    fn exclusive_candidate_order_and_dedup() {
        let cfg = StreamConfig {
            sample_rate: 48_000,
            channels: 2,
            ..Default::default()
        };
        let c = exclusive_candidates(&cfg, 44_100, 2);
        assert_eq!(c[0], (48_000, 2));
        assert_eq!(c[1], (44_100, 2));
        let mut sorted = c.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), c.len());
        assert!(c.contains(&(96_000, 2)));
    }
}
