//! Backend stub for platforms without virtual device support.

use std::sync::Arc;

use crate::error::{VdevError, VdevResult};
use crate::spec::{DevicePort, DeviceStats, VirtualDeviceSpec};

#[derive(Debug)]
pub struct Backend;

impl Backend {
    pub fn new() -> VdevResult<Self> {
        Err(VdevError::Unsupported)
    }

    pub fn create(
        &mut self,
        _spec: VirtualDeviceSpec,
        _port: DevicePort,
    ) -> VdevResult<Arc<DeviceStats>> {
        Err(VdevError::Unsupported)
    }

    pub fn remove(&mut self, _id: &str) -> VdevResult<()> {
        Err(VdevError::Unsupported)
    }

    pub fn rename(&mut self, _id: &str, _name: &str) -> VdevResult<()> {
        Err(VdevError::Unsupported)
    }
}
