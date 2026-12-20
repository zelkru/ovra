//! Format dispatch: one control/processor pair type for CLAP and VST3.

use crate::clap::{self, ClapControl, ClapProcessor};
use crate::descriptor::{PluginDescriptor, PluginFormat};
use crate::error::Result;
use crate::params::ParamInfo;
use crate::processor::{InsertProcessor, ProcessConfig};
use crate::vst3::{self, Vst3Control, Vst3Processor};

/// Load and activate the plugin class described by `descriptor`.
///
/// Call on the control thread. The returned [`PluginProcessor`] is `Send` and
/// goes to the audio thread; the [`PluginControl`] stays behind.
pub fn load_plugin(
    descriptor: &PluginDescriptor,
    config: ProcessConfig,
) -> Result<(PluginControl, PluginProcessor)> {
    match descriptor.format {
        PluginFormat::Clap => {
            let (c, p) = clap::load(descriptor, config)?;
            Ok((PluginControl::Clap(c), PluginProcessor::Clap(p)))
        }
        PluginFormat::Vst3 => {
            let (c, p) = vst3::load(descriptor, config)?;
            Ok((PluginControl::Vst3(c), PluginProcessor::Vst3(p)))
        }
    }
}

/// Control-thread half of a hosted plugin. Not `Send`.
#[derive(Debug)]
pub enum PluginControl {
    /// A CLAP plugin.
    Clap(ClapControl),
    /// A VST3 plugin.
    Vst3(Vst3Control),
}

/// Audio-thread half of a hosted plugin.
#[derive(Debug)]
pub enum PluginProcessor {
    /// A CLAP plugin.
    Clap(ClapProcessor),
    /// A VST3 plugin.
    Vst3(Vst3Processor),
}

impl PluginControl {
    /// What this instance was created from.
    pub fn descriptor(&self) -> &PluginDescriptor {
        match self {
            Self::Clap(c) => c.descriptor(),
            Self::Vst3(c) => c.descriptor(),
        }
    }

    /// Latency in samples as last read from the plugin.
    pub fn latency_samples(&self) -> u32 {
        match self {
            Self::Clap(c) => c.latency_samples(),
            Self::Vst3(c) => c.latency_samples(),
        }
    }

    /// Parameter list (CLAP plain ranges, VST3 normalized `0..=1`).
    pub fn params(&mut self) -> Vec<ParamInfo> {
        match self {
            Self::Clap(c) => c.params(),
            Self::Vst3(c) => c.params(),
        }
    }

    /// Queue a parameter change for the audio thread. Wait-free.
    pub fn set_param(&self, id: u32, value: f64) -> bool {
        match self {
            Self::Clap(c) => c.set_param(id, value),
            Self::Vst3(c) => c.set_param(id, value),
        }
    }

    /// Serialize the full plugin state to bytes.
    pub fn save_state(&mut self) -> Result<Vec<u8>> {
        match self {
            Self::Clap(c) => c.save_state(),
            Self::Vst3(c) => c.save_state(),
        }
    }

    /// Restore bytes produced by [`save_state`](Self::save_state).
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        match self {
            Self::Clap(c) => c.load_state(bytes),
            Self::Vst3(c) => c.load_state(bytes),
        }
    }

    /// True when the plugin has an editor this platform can show.
    pub fn has_editor(&mut self) -> bool {
        match self {
            Self::Clap(c) => c.has_editor(),
            Self::Vst3(c) => c.has_editor(),
        }
    }

    /// Open the plugin editor in its own window titled `title`, or bring it to
    /// the front when already open.
    ///
    /// Call on the thread that owns this control; that thread must pump
    /// window messages (a GUI event loop does). Platforms without editor
    /// support return [`PluginError::Unsupported`](crate::PluginError::Unsupported).
    pub fn open_editor(&mut self, title: &str) -> Result<()> {
        match self {
            Self::Clap(c) => c.open_editor(title),
            Self::Vst3(c) => c.open_editor(title),
        }
    }

    /// Close the editor window if open.
    pub fn close_editor(&mut self) {
        match self {
            Self::Clap(c) => c.close_editor(),
            Self::Vst3(c) => c.close_editor(),
        }
    }

    /// True while the editor is open. Turns false as soon as the user closes
    /// the window; call [`idle`](Self::idle) to finish the cleanup.
    pub fn editor_is_open(&self) -> bool {
        match self {
            Self::Clap(c) => c.editor_is_open(),
            Self::Vst3(c) => c.editor_is_open(),
        }
    }

    /// Service editor events (user resize, user close, plugin resize
    /// requests). Call regularly from the UI loop on the owning thread; cheap
    /// when no editor is open.
    pub fn idle(&mut self) {
        match self {
            Self::Clap(c) => c.idle(),
            Self::Vst3(c) => c.idle(),
        }
    }

    /// Stop and destroy the plugin. `processor` must be the matching half.
    pub fn close(self, processor: PluginProcessor) {
        match (self, processor) {
            (Self::Clap(c), PluginProcessor::Clap(p)) => c.close(p),
            (Self::Vst3(c), PluginProcessor::Vst3(p)) => c.close(p),
            // A mismatched pair cannot come from `load_plugin`; dropping both is safe.
            _ => {}
        }
    }
}

impl InsertProcessor for PluginProcessor {
    fn process(&mut self, channels: &mut [&mut [f32]; 2]) {
        match self {
            Self::Clap(p) => p.process(channels),
            Self::Vst3(p) => p.process(channels),
        }
    }

    fn latency_samples(&self) -> u32 {
        match self {
            Self::Clap(p) => p.latency_samples(),
            Self::Vst3(p) => p.latency_samples(),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Clap(p) => p.reset(),
            Self::Vst3(p) => p.reset(),
        }
    }
}

/// A plugin used from a single thread: control and processor together.
///
/// Convenient for offline rendering, tests, and tools. Real-time code uses
/// [`load_plugin`] and moves the processor to the audio thread.
#[derive(Debug)]
pub struct PluginInstance {
    control: Option<PluginControl>,
    processor: Option<PluginProcessor>,
}

impl PluginInstance {
    /// Load and activate a plugin. See [`load_plugin`].
    pub fn load(descriptor: &PluginDescriptor, config: ProcessConfig) -> Result<Self> {
        let (c, p) = load_plugin(descriptor, config)?;
        Ok(Self {
            control: Some(c),
            processor: Some(p),
        })
    }

    /// Control half.
    pub fn control(&mut self) -> &mut PluginControl {
        self.control.as_mut().expect("present until drop")
    }

    /// Split into the two halves, e.g. to send the processor to another thread.
    pub fn into_parts(mut self) -> (PluginControl, PluginProcessor) {
        (
            self.control.take().expect("present until drop"),
            self.processor.take().expect("present until drop"),
        )
    }
}

impl PluginInstance {
    /// Process a stereo block in place.
    pub fn process(&mut self, channels: &mut [&mut [f32]; 2]) {
        if let Some(p) = &mut self.processor {
            p.process(channels);
        }
    }

    /// Latency in samples.
    pub fn latency_samples(&self) -> u32 {
        self.processor.as_ref().map_or(0, |p| p.latency_samples())
    }

    /// See [`PluginControl::has_editor`].
    pub fn has_editor(&mut self) -> bool {
        self.control().has_editor()
    }

    /// See [`PluginControl::open_editor`].
    pub fn open_editor(&mut self, title: &str) -> Result<()> {
        self.control().open_editor(title)
    }

    /// See [`PluginControl::close_editor`].
    pub fn close_editor(&mut self) {
        self.control().close_editor();
    }

    /// See [`PluginControl::editor_is_open`].
    pub fn editor_is_open(&mut self) -> bool {
        self.control().editor_is_open()
    }

    /// See [`PluginControl::idle`].
    pub fn idle(&mut self) {
        self.control().idle();
    }

    /// Clear plugin state.
    pub fn reset(&mut self) {
        if let Some(p) = &mut self.processor {
            p.reset();
        }
    }
}

impl Drop for PluginInstance {
    fn drop(&mut self) {
        if let (Some(c), Some(p)) = (self.control.take(), self.processor.take()) {
            c.close(p);
        }
    }
}

// The audio half must be movable to the audio thread.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<PluginProcessor>();
};

/// Load a plugin straight from a file the user picked, with no scanning.
///
/// `id` selects the class inside the file; `None` takes the first audio
/// effect (or the only class). The path may be anything accepted by
/// [`crate::scan::describe_file`]. Scene data storing
/// `{ format, id, path }` can call [`load_plugin`] with a descriptor instead.
pub fn load_plugin_file(
    path: &std::path::Path,
    id: Option<&str>,
    config: ProcessConfig,
) -> Result<(PluginControl, PluginProcessor)> {
    let descriptors = crate::scan::describe_file(path)?;
    let chosen = match id {
        Some(id) => descriptors.iter().find(|d| d.id == id),
        None => descriptors
            .iter()
            .find(|d| d.is_effect)
            .or(descriptors.first()),
    }
    .ok_or_else(|| crate::error::PluginError::NotFound(id.unwrap_or("<first effect>").into()))?;
    load_plugin(chosen, config)
}
