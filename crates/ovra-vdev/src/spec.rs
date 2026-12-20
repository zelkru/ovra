//! Device specification, ring ports and PipeWire node property generation.

use std::sync::atomic::{AtomicBool, AtomicU64};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::error::{VdevError, VdevResult};

/// Direction of a virtual device, from the point of view of applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VirtualKind {
    /// Playback device that applications play into. The engine receives audio.
    Sink,
    /// Recording device (virtual microphone). The engine supplies audio.
    Source,
}

/// Description of one virtual device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualDeviceSpec {
    /// Stable identifier: lowercase ASCII letters, digits, `-` and `_`.
    /// The node is named `ovra.<id>`.
    pub id: String,
    /// Name shown to users in device pickers.
    pub name: String,
    pub kind: VirtualKind,
    /// Interleaved channel count. Only 2 is supported.
    pub channels: u32,
    pub sample_rate: u32,
    /// Requested graph quantum for this node, in frames.
    pub latency_frames: u32,
    /// Keep the device from ever being chosen as a default (B buses).
    pub low_priority: bool,
}

const MAX_ID_LEN: usize = 48;
const MAX_NAME_LEN: usize = 64;

/// Session priority for devices that must never become a default.
pub const LOW_SESSION_PRIORITY: i32 = 10;

pub(crate) fn validate_name(name: &str) -> VdevResult<()> {
    if name.trim().is_empty() {
        return Err(VdevError::InvalidSpec("name is empty".into()));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(VdevError::InvalidSpec(format!(
            "name longer than {MAX_NAME_LEN} characters"
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(VdevError::InvalidSpec(
            "name contains control characters".into(),
        ));
    }
    Ok(())
}

impl VirtualDeviceSpec {
    /// A stereo spec with common defaults (48 kHz, 128 frames).
    pub fn stereo(id: &str, name: &str, kind: VirtualKind) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            kind,
            channels: 2,
            sample_rate: 48_000,
            latency_frames: 128,
            low_priority: kind == VirtualKind::Source,
        }
    }

    /// The PipeWire node name, `ovra.<id>`.
    pub fn node_name(&self) -> String {
        format!("ovra.{}", self.id)
    }

    /// Checks every field.
    pub fn validate(&self) -> VdevResult<()> {
        let bad = |m: &str| Err(VdevError::InvalidSpec(m.to_owned()));
        if self.id.is_empty() || self.id.len() > MAX_ID_LEN {
            return bad("id must be 1 to 48 characters");
        }
        if !self
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            return bad("id may only contain a-z, 0-9, '-' and '_'");
        }
        validate_name(&self.name)?;
        if self.channels != 2 {
            return bad("only 2 channels are supported");
        }
        if !(8_000..=384_000).contains(&self.sample_rate) {
            return bad("sample rate must be between 8000 and 384000 Hz");
        }
        if !(16..=16_384).contains(&self.latency_frames) {
            return bad("latency must be between 16 and 16384 frames");
        }
        Ok(())
    }
}

/// Node properties for a device, as key/value pairs ready to hand to
/// `pw_properties`. Pure so it can be tested everywhere.
pub fn node_properties(spec: &VirtualDeviceSpec) -> Vec<(&'static str, String)> {
    let class = match spec.kind {
        VirtualKind::Sink => "Audio/Sink",
        VirtualKind::Source => "Audio/Source",
    };
    let mut props = vec![
        ("media.type", "Audio".to_owned()),
        ("media.category", "Duplex".to_owned()),
        ("media.class", class.to_owned()),
        ("node.name", spec.node_name()),
        ("node.description", spec.name.clone()),
        ("node.nick", spec.name.clone()),
        ("node.virtual", "true".to_owned()),
        ("node.pause-on-idle", "false".to_owned()),
        ("application.name", "Ovra".to_owned()),
        ("audio.channels", spec.channels.to_string()),
        ("audio.position", "[ FL FR ]".to_owned()),
        (
            "node.latency",
            format!("{}/{}", spec.latency_frames, spec.sample_rate),
        ),
        ("node.rate", format!("1/{}", spec.sample_rate)),
    ];
    if spec.low_priority {
        props.push(("priority.session", LOW_SESSION_PRIORITY.to_string()));
        props.push(("priority.driver", LOW_SESSION_PRIORITY.to_string()));
    }
    props
}

/// Counters shared between the real-time callback and the rest of the app.
#[derive(Debug, Default)]
pub struct DeviceStats {
    /// Stereo frames moved through the ring.
    pub frames: AtomicU64,
    /// Sink: samples dropped because the ring was full. Source: callbacks
    /// where the ring ran dry and silence was inserted.
    pub xruns: AtomicU64,
    /// True while the node is in the streaming state.
    pub streaming: AtomicBool,
}

/// The platform side of a device's ring.
#[derive(Debug)]
pub enum DevicePort {
    /// Sink: the backend pushes interleaved stereo samples received from apps.
    Sink(Producer<f32>),
    /// Source: the backend pops interleaved stereo samples to hand to apps.
    Source(Consumer<f32>),
}

impl DevicePort {
    pub fn kind(&self) -> VirtualKind {
        match self {
            DevicePort::Sink(_) => VirtualKind::Sink,
            DevicePort::Source(_) => VirtualKind::Source,
        }
    }
}

/// The engine side of a device's ring.
#[derive(Debug)]
pub enum EngineEnd {
    /// Sink: the engine pops what applications played.
    SinkReader(Consumer<f32>),
    /// Source: the engine pushes the bus mix.
    SourceWriter(Producer<f32>),
}

/// Creates a ring of `frames` stereo frames for a device of `kind`, returning
/// the backend port and the engine end.
pub fn device_ring(kind: VirtualKind, frames: usize) -> (DevicePort, EngineEnd) {
    let (p, c) = RingBuffer::<f32>::new(frames.max(1) * 2);
    match kind {
        VirtualKind::Sink => (DevicePort::Sink(p), EngineEnd::SinkReader(c)),
        VirtualKind::Source => (DevicePort::Source(c), EngineEnd::SourceWriter(p)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop<'a>(p: &'a [(&'static str, String)], k: &str) -> Option<&'a str> {
        p.iter().find(|(key, _)| *key == k).map(|(_, v)| v.as_str())
    }

    #[test]
    fn sink_properties() {
        let spec = VirtualDeviceSpec::stereo("system", "Ovra System", VirtualKind::Sink);
        let p = node_properties(&spec);
        assert_eq!(prop(&p, "media.class"), Some("Audio/Sink"));
        assert_eq!(prop(&p, "node.name"), Some("ovra.system"));
        assert_eq!(prop(&p, "node.description"), Some("Ovra System"));
        assert_eq!(prop(&p, "node.virtual"), Some("true"));
        assert_eq!(prop(&p, "node.latency"), Some("128/48000"));
        assert_eq!(prop(&p, "audio.position"), Some("[ FL FR ]"));
        assert_eq!(prop(&p, "priority.session"), None);
    }

    #[test]
    fn source_defaults_to_low_priority() {
        let spec = VirtualDeviceSpec::stereo("b2", "Class Mic", VirtualKind::Source);
        assert!(spec.low_priority);
        let p = node_properties(&spec);
        assert_eq!(prop(&p, "media.class"), Some("Audio/Source"));
        assert_eq!(prop(&p, "priority.session"), Some("10"));
    }

    #[test]
    fn validation() {
        let ok = VirtualDeviceSpec::stereo("a-1_b", "Name", VirtualKind::Sink);
        assert!(ok.validate().is_ok());
        let mut s = ok.clone();
        s.id = "Bad Id".into();
        assert!(s.validate().is_err());
        s = ok.clone();
        s.id.clear();
        assert!(s.validate().is_err());
        s = ok.clone();
        s.name = "  ".into();
        assert!(s.validate().is_err());
        s = ok.clone();
        s.name = "tab\there".into();
        assert!(s.validate().is_err());
        s = ok.clone();
        s.channels = 6;
        assert!(s.validate().is_err());
        s = ok.clone();
        s.sample_rate = 100;
        assert!(s.validate().is_err());
        s = ok;
        s.latency_frames = 4;
        assert!(s.validate().is_err());
    }

    #[test]
    fn ring_roundtrip() {
        let (port, end) = device_ring(VirtualKind::Sink, 8);
        assert_eq!(port.kind(), VirtualKind::Sink);
        let (DevicePort::Sink(mut p), EngineEnd::SinkReader(mut c)) = (port, end) else {
            panic!("wrong ends");
        };
        p.push(0.5).unwrap();
        assert_eq!(c.pop().unwrap(), 0.5);
        let (port, _) = device_ring(VirtualKind::Source, 8);
        assert_eq!(port.kind(), VirtualKind::Source);
    }
}
