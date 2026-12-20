//! Parameter metadata and the lock-free mailbox from control to audio thread.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A plugin parameter.
///
/// Values use the plugin's native range: CLAP plain values (`min..=max`), VST3
/// normalized values (`0.0..=1.0`, with `min = 0` and `max = 1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamInfo {
    /// Stable parameter id.
    pub id: u32,
    /// Display name.
    pub name: String,
    /// Group or module path, may be empty.
    pub group: String,
    /// Unit label (VST3 only), may be empty.
    pub units: String,
    /// Minimum value.
    pub min: f64,
    /// Maximum value.
    pub max: f64,
    /// Default value.
    pub default: f64,
    /// Number of discrete steps; 0 for continuous parameters.
    pub step_count: u32,
    /// The host may automate it.
    pub automatable: bool,
    /// Not meant for the user to see.
    pub hidden: bool,
    /// The plugin reports it but does not accept writes.
    pub read_only: bool,
    /// This is the plugin's own bypass switch.
    pub is_bypass: bool,
}

/// One slot per parameter. The control thread writes, the audio thread drains.
///
/// All operations are wait-free and allocation-free after construction.
#[derive(Debug)]
pub struct ParamInbox {
    ids: Box<[u32]>,
    values: Box<[AtomicU64]>,
    dirty: Box<[AtomicBool]>,
    any: AtomicBool,
}

impl ParamInbox {
    /// Mailbox for the given parameter ids.
    pub fn new(ids: impl IntoIterator<Item = u32>) -> Self {
        let ids: Box<[u32]> = ids.into_iter().collect();
        let n = ids.len();
        Self {
            ids,
            values: (0..n).map(|_| AtomicU64::new(0)).collect(),
            dirty: (0..n).map(|_| AtomicBool::new(false)).collect(),
            any: AtomicBool::new(false),
        }
    }

    /// Post a new value. Returns false when `id` is unknown. Later writes to
    /// the same parameter overwrite earlier ones that were not yet drained.
    pub fn set(&self, id: u32, value: f64) -> bool {
        let Some(i) = self.ids.iter().position(|&x| x == id) else {
            return false;
        };
        self.values[i].store(value.to_bits(), Ordering::Relaxed);
        self.dirty[i].store(true, Ordering::Release);
        self.any.store(true, Ordering::Release);
        true
    }

    /// Call `f(id, value)` for up to `max` pending changes. Anything beyond
    /// `max` stays pending for the next call.
    pub fn drain(&self, max: usize, mut f: impl FnMut(u32, f64)) {
        if !self.any.swap(false, Ordering::Acquire) {
            return;
        }
        let mut sent = 0;
        for i in 0..self.ids.len() {
            if self.dirty[i].load(Ordering::Acquire) {
                if sent == max {
                    self.any.store(true, Ordering::Release);
                    return;
                }
                self.dirty[i].store(false, Ordering::Relaxed);
                f(
                    self.ids[i],
                    f64::from_bits(self.values[i].load(Ordering::Relaxed)),
                );
                sent += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_delivers_latest_value_once() {
        let inbox = ParamInbox::new([10, 20, 30]);
        assert!(inbox.set(20, 0.25));
        assert!(inbox.set(20, 0.75));
        assert!(!inbox.set(99, 1.0));
        let mut got = vec![];
        inbox.drain(8, |id, v| got.push((id, v)));
        assert_eq!(got, vec![(20, 0.75)]);
        got.clear();
        inbox.drain(8, |id, v| got.push((id, v)));
        assert!(got.is_empty());
    }

    #[test]
    fn inbox_respects_max() {
        let inbox = ParamInbox::new([1, 2, 3]);
        for id in [1, 2, 3] {
            inbox.set(id, id as f64);
        }
        let mut n = 0;
        inbox.drain(2, |_, _| n += 1);
        assert_eq!(n, 2);
        inbox.drain(2, |_, _| n += 1);
        assert_eq!(n, 3);
    }
}
