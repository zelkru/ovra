//! Device enumeration and lookup on the platform backend.

use ovra_backend::{Backend, Direction};

use crate::{device_err, EngineError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceDirection {
    Input,
    Output,
}

impl From<DeviceDirection> for Direction {
    fn from(d: DeviceDirection) -> Self {
        match d {
            DeviceDirection::Input => Direction::Input,
            DeviceDirection::Output => Direction::Output,
        }
    }
}

/// A device as presented to front ends.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub direction: DeviceDirection,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_default: bool,
    /// Smallest shared-mode period in frames, when the backend reports it.
    pub min_period_frames: Option<u32>,
    /// Smallest exclusive-mode period in frames, when the backend reports it.
    pub exclusive_min_period_frames: Option<u32>,
}

/// Lists every input and output device on the platform backend.
pub fn list_devices() -> Result<Vec<DeviceInfo>, EngineError> {
    let backend = ovra_backend::default_backend();
    Ok(backend
        .devices()
        .map_err(device_err)?
        .into_iter()
        .map(|d| DeviceInfo {
            name: d.name,
            direction: match d.direction {
                Direction::Input => DeviceDirection::Input,
                Direction::Output => DeviceDirection::Output,
            },
            channels: d.channels,
            sample_rate: d.default_sample_rate,
            is_default: d.is_default,
            min_period_frames: d.min_period_frames,
            exclusive_min_period_frames: d.exclusive_min_period_frames,
        })
        .collect())
}

/// Finds a device whose name equals `query`, or failing that contains it,
/// case-insensitively. Exact matches win so "CABLE Input" never resolves to
/// "CABLE Input 16ch". `None` selects the system default device.
pub(crate) fn find(
    backend: &dyn Backend,
    direction: DeviceDirection,
    query: Option<&str>,
) -> Result<ovra_backend::DeviceInfo, EngineError> {
    let direction = Direction::from(direction);
    let devices = backend.devices().map_err(device_err)?;
    let mut of_dir = devices.into_iter().filter(|d| d.direction == direction);
    let Some(query) = query else {
        return of_dir
            .find(|d| d.is_default)
            .ok_or_else(|| EngineError::Device(format!("no default {direction:?} device")));
    };
    let q = query.to_lowercase();
    let mut partial = None;
    for d in of_dir {
        let n = d.name.to_lowercase();
        if n == q || d.id.as_str() == query {
            return Ok(d);
        }
        if partial.is_none() && n.contains(&q) {
            partial = Some(d);
        }
    }
    partial.ok_or_else(|| EngineError::Device(format!("device not found: {query}")))
}

/// True for devices that are virtual cables or another mixer's endpoints,
/// recognized by name.
pub fn is_virtual_cable(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "voicemeeter",
        "vb-audio",
        "cable input",
        "cable output",
        "vaio",
        "virtual audio cable",
    ]
    .iter()
    .any(|k| n.contains(k))
}

#[cfg(test)]
mod tests {
    use super::is_virtual_cable;

    #[test]
    fn recognizes_virtual_cables() {
        assert!(is_virtual_cable(
            "Voicemeeter Out B1 (VB-Audio Voicemeeter VAIO)"
        ));
        assert!(is_virtual_cable("CABLE Output (VB-Audio Virtual Cable)"));
        assert!(!is_virtual_cable("Microphone (fifine Microphone)"));
        assert!(!is_virtual_cable(
            "Headset Earphone (CORSAIR VOID ELITE Wireless Gaming Dongle)"
        ));
    }
}
