use crate::spec::VirtualKind;

/// Errors from the virtual device layer.
#[derive(Debug, thiserror::Error)]
pub enum VdevError {
    /// This platform has no virtual device backend.
    #[error("virtual devices are not supported on this platform")]
    Unsupported,
    #[error("invalid device specification: {0}")]
    InvalidSpec(String),
    #[error("a device with id `{0}` already exists")]
    Duplicate(String),
    #[error("no device with id `{0}`")]
    NotFound(String),
    #[error("the ring end does not match the device kind (expected a port for a {expected:?})")]
    PortMismatch { expected: VirtualKind },
    /// The audio server refused the request or the backend thread is gone.
    #[error("audio server error: {0}")]
    Backend(String),
}

pub type VdevResult<T> = Result<T, VdevError>;
