//! Error type shared by the whole crate.

use std::path::PathBuf;
use std::time::Duration;

/// Result alias used across `ovra-plugin`.
pub type Result<T, E = PluginError> = std::result::Result<T, E>;

/// Everything that can go wrong while scanning, loading, or running a plugin.
#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    /// Filesystem or process I/O failure.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON (de)serialization failure.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    /// The plugin binary could not be loaded or does not export the expected entry points.
    #[error("cannot load {path}: {reason}")]
    Load {
        /// Plugin file or bundle.
        path: PathBuf,
        /// Human-readable reason.
        reason: String,
    },
    /// No class or plugin with the requested identifier exists in the file.
    #[error("plugin id {0:?} not found")]
    NotFound(String),
    /// The plugin refused an operation or returned an invalid result.
    #[error("plugin error: {0}")]
    Plugin(String),
    /// The out-of-process scanner exceeded its time budget and was killed.
    #[error("scanner timed out after {0:?}")]
    Timeout(Duration),
    /// The out-of-process scanner died or produced unusable output.
    #[error("scanner failed: {0}")]
    Scanner(String),
    /// The plugin is on the blocklist.
    #[error("{0} is blocklisted")]
    Blocked(PathBuf),
    /// The operation is not available for this format or platform.
    #[error("unsupported: {0}")]
    Unsupported(String),
}

impl PluginError {
    pub(crate) fn load(path: &std::path::Path, reason: impl std::fmt::Display) -> Self {
        Self::Load {
            path: path.to_path_buf(),
            reason: reason.to_string(),
        }
    }
}
