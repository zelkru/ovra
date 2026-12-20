//! CLAP and VST3 plugin hosting for Ovra.
//!
//! * [`scan`]: discovery, `moduleinfo.json`, cache, blocklist, out-of-process scanner.
//! * [`InsertProcessor`]: the format-neutral real-time interface used by insert slots.
//! * [`clap`] and [`vst3`]: the two format back ends.
//! * [`load_plugin`]: pick the back end from a [`PluginDescriptor`].
//!
//! Loading a plugin executes third-party code. Scanning must go through
//! [`scan::scan_out_of_process`]; only instantiate plugins the user selected.

pub mod clap;
mod descriptor;
#[cfg(windows)]
mod editor;
mod error;
mod instance;
mod params;
mod processor;
pub mod scan;
pub mod vst3;

pub use descriptor::{PluginDescriptor, PluginFormat};
pub use error::{PluginError, Result};
pub use instance::{load_plugin, load_plugin_file, PluginControl, PluginInstance, PluginProcessor};
pub use params::{ParamInbox, ParamInfo};
pub use processor::{InsertProcessor, ProcessConfig};
