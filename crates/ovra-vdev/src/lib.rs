//! Virtual audio devices for Ovra.
//!
//! The crate exposes a platform-neutral manager, [`VirtualDevices`], that
//! creates operating-system audio endpoints owned by the running engine:
//!
//! * a [`VirtualKind::Sink`] is a playback device applications render into
//!   (a "virtual input" strip); the engine receives its audio;
//! * a [`VirtualKind::Source`] is a recording device (a microphone) fed by an
//!   Ovra bus; the engine supplies its audio.
//!
//! The data path is lock-free. Both directions use an `rtrb` single-producer
//! single-consumer ring of interleaved `f32` stereo samples. The engine is the
//! clock master: it drains sink rings and fills source rings from its own
//! callback, and the platform side never blocks or allocates while moving
//! samples. Use [`device_ring`] to create a ring pair for a device.
//!
//! Only Linux (PipeWire) has a backend today. Everywhere else
//! [`VirtualDevices::new`] returns [`VdevError::Unsupported`].

mod error;
mod persist;
mod spec;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod unsupported;

#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(not(target_os = "linux"))]
use unsupported as backend;

pub use error::{VdevError, VdevResult};
pub use persist::{pipewire_conf, systemd_user_unit, CONF_FILE_NAME, UNIT_FILE_NAME};
pub use spec::{
    device_ring, node_properties, DevicePort, DeviceStats, EngineEnd, VirtualDeviceSpec,
    VirtualKind,
};

use std::sync::Arc;

/// Handle to a live virtual device. Dropping it does not remove the device;
/// call [`VirtualDevices::remove`].
#[derive(Debug, Clone)]
pub struct VirtualDeviceHandle {
    id: String,
    kind: VirtualKind,
    stats: Arc<DeviceStats>,
}

impl VirtualDeviceHandle {
    pub(crate) fn new(id: String, kind: VirtualKind, stats: Arc<DeviceStats>) -> Self {
        Self { id, kind, stats }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn kind(&self) -> VirtualKind {
        self.kind
    }

    /// Counters updated from the real-time callback.
    pub fn stats(&self) -> &Arc<DeviceStats> {
        &self.stats
    }
}

/// Creates, renames and removes virtual devices.
///
/// On Linux this owns a dedicated PipeWire main-loop thread. All methods are
/// blocking requests to that thread and must not be called from a real-time
/// audio callback.
#[derive(Debug)]
pub struct VirtualDevices {
    inner: backend::Backend,
}

impl VirtualDevices {
    /// Connects to the platform audio server.
    pub fn new() -> VdevResult<Self> {
        Ok(Self {
            inner: backend::Backend::new()?,
        })
    }

    /// Creates a device. `port` must match `spec.kind`: the producer end of a
    /// ring for a sink, the consumer end for a source.
    pub fn create(
        &mut self,
        spec: VirtualDeviceSpec,
        port: DevicePort,
    ) -> VdevResult<VirtualDeviceHandle> {
        spec.validate()?;
        if port.kind() != spec.kind {
            return Err(VdevError::PortMismatch {
                expected: spec.kind,
            });
        }
        let kind = spec.kind;
        let id = spec.id.clone();
        let stats = self.inner.create(spec, port)?;
        Ok(VirtualDeviceHandle::new(id, kind, stats))
    }

    /// Removes a device from the operating system.
    pub fn remove(&mut self, id: &str) -> VdevResult<()> {
        self.inner.remove(id)
    }

    /// Changes the description users see for a device, without interrupting
    /// audio.
    pub fn rename(&mut self, id: &str, name: &str) -> VdevResult<()> {
        spec::validate_name(name)?;
        self.inner.rename(id, name)
    }
}
