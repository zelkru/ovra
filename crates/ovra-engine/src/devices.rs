//! Device enumeration and lookup.

use cpal::traits::{DeviceTrait, HostTrait};

use crate::{device_err, EngineError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceDirection {
    Input,
    Output,
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub direction: DeviceDirection,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
}

pub(crate) fn name_of(device: &cpal::Device) -> String {
    device
        .description()
        .map(|d| d.name().to_owned())
        .unwrap_or_else(|_| "<unnamed device>".into())
}

pub(crate) fn rate_of(config: &cpal::SupportedStreamConfig) -> u32 {
    #[allow(clippy::useless_conversion)]
    u32::from(config.sample_rate())
}

/// Lists every input and output device on the default host.
pub fn list_devices() -> Result<Vec<DeviceInfo>, EngineError> {
    let host = cpal::default_host();
    let default_in = host.default_input_device().map(|d| name_of(&d));
    let default_out = host.default_output_device().map(|d| name_of(&d));
    let mut out = Vec::new();
    for d in host.input_devices().map_err(device_err)? {
        if let Ok(c) = d.default_input_config() {
            let name = name_of(&d);
            out.push(DeviceInfo {
                is_default: default_in.as_deref() == Some(name.as_str()),
                name,
                direction: DeviceDirection::Input,
                channels: c.channels(),
                sample_rate: rate_of(&c),
            });
        }
    }
    for d in host.output_devices().map_err(device_err)? {
        if let Ok(c) = d.default_output_config() {
            let name = name_of(&d);
            out.push(DeviceInfo {
                is_default: default_out.as_deref() == Some(name.as_str()),
                name,
                direction: DeviceDirection::Output,
                channels: c.channels(),
                sample_rate: rate_of(&c),
            });
        }
    }
    Ok(out)
}

/// Finds a device whose name equals `query`, or failing that contains it,
/// case-insensitively. Exact matches win so "CABLE Input" never resolves to
/// "CABLE Input 16ch".
fn find(
    devices: impl Iterator<Item = cpal::Device>,
    query: &str,
) -> Result<cpal::Device, EngineError> {
    let q = query.to_lowercase();
    let mut partial = None;
    for d in devices {
        let n = name_of(&d).to_lowercase();
        if n == q {
            return Ok(d);
        }
        if partial.is_none() && n.contains(&q) {
            partial = Some(d);
        }
    }
    partial.ok_or_else(|| EngineError::Device(format!("no device matches \"{query}\"")))
}

pub(crate) fn find_input(host: &cpal::Host, query: &str) -> Result<cpal::Device, EngineError> {
    find(host.input_devices().map_err(device_err)?, query)
}

pub(crate) fn find_output(host: &cpal::Host, query: &str) -> Result<cpal::Device, EngineError> {
    find(host.output_devices().map_err(device_err)?, query)
}
