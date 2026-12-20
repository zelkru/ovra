//! CLAP hosting on top of `clack-host`.
//!
//! [`load`] returns a pair: a [`ClapControl`] that stays on the control (main)
//! thread, and a [`ClapProcessor`] that moves to the audio thread. Close the
//! pair with [`ClapControl::close`] so the plugin is deactivated cleanly.

use crate::descriptor::{classify_clap, PluginDescriptor, PluginFormat};
use crate::error::{PluginError, Result};
use crate::params::{ParamInbox, ParamInfo};
use crate::processor::{chunks, InsertProcessor, ProcessConfig};
use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::gui::{GuiSize, HostGui, HostGuiImpl, PluginGui};
use clack_extensions::latency::{HostLatency, HostLatencyImpl, PluginLatency};
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamInfoBuffer,
    ParamInfoFlags, ParamRescanFlags, PluginParams,
};
use clack_extensions::state::{HostState, HostStateImpl, PluginState};
use clack_host::events::event_types::ParamValueEvent;
use clack_host::events::io::EventBuffer;
use clack_host::events::Pckn;
use clack_host::prelude::*;
use std::ffi::CString;
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

mod editor;

/// Maximum parameter events injected per block.
const MAX_PARAM_EVENTS: usize = 64;

#[derive(Default)]
struct ClapShared {
    restart: AtomicBool,
    latency_changed: AtomicBool,
    state_dirty: AtomicBool,
    params_rescan: AtomicBool,
    /// Client size requested by the plugin editor, packed `w << 32 | h`; 0 when none.
    gui_resize: AtomicU64,
    /// The plugin reported that its editor closed or was destroyed.
    gui_closed: AtomicBool,
}

impl SharedHandler<'_> for ClapShared {
    fn request_restart(&self) {
        self.restart.store(true, Ordering::Release);
    }
    fn request_process(&self) {}
    fn request_callback(&self) {}
}

impl HostParamsImplShared for ClapShared {
    fn request_flush(&self) {}
}

impl HostGuiImpl for ClapShared {
    fn resize_hints_changed(&self) {}

    fn request_resize(&self, new_size: GuiSize) -> Result<(), clack_host::prelude::HostError> {
        let packed = (u64::from(new_size.width) << 32) | u64::from(new_size.height);
        self.gui_resize.store(packed, Ordering::Release);
        Ok(())
    }

    fn request_show(&self) -> Result<(), clack_host::prelude::HostError> {
        Ok(())
    }

    fn request_hide(&self) -> Result<(), clack_host::prelude::HostError> {
        self.gui_closed.store(true, Ordering::Release);
        Ok(())
    }

    fn closed(&self, _was_destroyed: bool) {
        self.gui_closed.store(true, Ordering::Release);
    }
}

struct ClapMain<'a> {
    shared: &'a ClapShared,
}

impl<'a> MainThreadHandler<'a> for ClapMain<'a> {}

impl HostLatencyImpl for ClapMain<'_> {
    fn changed(&self) {
        self.shared.latency_changed.store(true, Ordering::Release);
    }
}

impl HostStateImpl for ClapMain<'_> {
    fn mark_dirty(&self) {
        self.shared.state_dirty.store(true, Ordering::Release);
    }
}

impl HostParamsImplMainThread for ClapMain<'_> {
    fn rescan(&self, _flags: ParamRescanFlags) {
        self.shared.params_rescan.store(true, Ordering::Release);
    }
    fn clear(&self, _param_id: ClapId, _flags: ParamClearFlags) {}
}

struct ClapHost;

impl HostHandlers for ClapHost {
    type Shared<'a> = ClapShared;
    type MainThread<'a> = ClapMain<'a>;
    type AudioProcessor<'a> = ();

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &Self::Shared<'_>) {
        builder
            .register::<HostLatency>()
            .register::<HostState>()
            .register::<HostParams>()
            .register::<HostGui>();
    }
}

fn host_info() -> HostInfo {
    HostInfo::new(
        "Ovra",
        "Ovra contributors",
        "https://github.com/zelkru/ovra",
        env!("CARGO_PKG_VERSION"),
    )
    .expect("static host info contains no NUL")
}

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn cstr_string(s: Option<&std::ffi::CStr>) -> String {
    s.map(|c| c.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn descriptors_of(entry: &PluginEntry, path: &Path) -> Vec<PluginDescriptor> {
    let Some(factory) = entry.get_plugin_factory() else {
        return Vec::new();
    };
    factory
        .plugin_descriptors()
        .filter_map(|d| {
            let id = d.id()?.to_string_lossy().into_owned();
            let features: Vec<String> = d
                .features()
                .map(|f| f.to_string_lossy().into_owned())
                .collect();
            let (is_effect, is_instrument) = classify_clap(&features);
            Some(PluginDescriptor {
                format: PluginFormat::Clap,
                id,
                name: cstr_string(d.name()),
                vendor: cstr_string(d.vendor()),
                version: cstr_string(d.version()),
                path: path.to_path_buf(),
                categories: features,
                is_effect,
                is_instrument,
            })
        })
        .collect()
}

/// List the plugins inside a `.clap` file by loading it.
///
/// This executes plugin code: run it through the out-of-process scanner.
pub fn scan_file(path: &Path) -> Result<Vec<PluginDescriptor>> {
    // SAFETY: loading a shared library runs its initializers; the caller is the
    // isolated scanner process (or accepts that risk).
    let entry = unsafe { PluginEntry::load(path) }.map_err(|e| PluginError::load(path, e))?;
    Ok(descriptors_of(&entry, path))
}

/// Main-thread half of a loaded CLAP plugin.
pub struct ClapControl {
    instance: PluginInstance<ClapHost>,
    descriptor: PluginDescriptor,
    state_ext: Option<PluginState>,
    params_ext: Option<PluginParams>,
    latency_ext: Option<PluginLatency>,
    #[cfg_attr(not(windows), allow(dead_code))]
    gui_ext: Option<PluginGui>,
    #[cfg(windows)]
    editor: Option<editor::ClapEditor>,
    inbox: Arc<ParamInbox>,
    latency: Arc<AtomicU32>,
}

impl std::fmt::Debug for ClapControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClapControl")
            .field("plugin", &self.descriptor.name)
            .finish_non_exhaustive()
    }
}

/// Audio-thread half of a loaded CLAP plugin.
pub struct ClapProcessor {
    processor: StartedPluginAudioProcessor<ClapHost>,
    in_ports: AudioPorts,
    out_ports: AudioPorts,
    in_channels: usize,
    out_channels: usize,
    in_buf: [Vec<f32>; 2],
    out_buf: [Vec<f32>; 2],
    events: EventBuffer,
    inbox: Arc<ParamInbox>,
    latency: Arc<AtomicU32>,
    max_block: usize,
    steady_time: u64,
    failed: bool,
}

impl std::fmt::Debug for ClapProcessor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClapProcessor")
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

/// Load `descriptor.path`, instantiate `descriptor.id`, and activate it.
///
/// Must run on the control thread. Executes plugin code.
pub fn load(
    descriptor: &PluginDescriptor,
    config: ProcessConfig,
) -> Result<(ClapControl, ClapProcessor)> {
    // SAFETY: see `scan_file`; loading is inherently trusting the plugin binary.
    let entry = unsafe { PluginEntry::load(&descriptor.path) }
        .map_err(|e| PluginError::load(&descriptor.path, e))?;
    load_from_entry(entry, descriptor.clone(), config)
}

/// Like [`load`] but with an already loaded entry (also used by tests, which
/// host statically linked plugins without touching the filesystem).
pub fn load_from_entry(
    entry: PluginEntry,
    descriptor: PluginDescriptor,
    config: ProcessConfig,
) -> Result<(ClapControl, ClapProcessor)> {
    let id = CString::new(descriptor.id.clone())
        .map_err(|_| PluginError::NotFound(descriptor.id.clone()))?;
    let mut instance = PluginInstance::<ClapHost>::new(
        |_| ClapShared::default(),
        |shared| ClapMain { shared },
        &entry,
        &id,
        &host_info(),
    )
    .map_err(|e| match e {
        PluginInstanceError::PluginNotFound => PluginError::NotFound(descriptor.id.clone()),
        other => PluginError::Plugin(other.to_string()),
    })?;

    let shared = instance.plugin_shared_handle();
    let state_ext = shared.get_extension::<PluginState>();
    let params_ext = shared.get_extension::<PluginParams>();
    let latency_ext = shared.get_extension::<PluginLatency>();
    let gui_ext = shared.get_extension::<PluginGui>();
    let ports_ext = shared.get_extension::<PluginAudioPorts>();

    let (in_channels, out_channels) = match ports_ext {
        Some(ports) => {
            let handle = instance.plugin_handle();
            let mut buf = AudioPortInfoBuffer::new();
            let mut count = |is_input: bool| -> usize {
                if ports.count(&handle, is_input) == 0 {
                    return 0;
                }
                ports
                    .get(&handle, 0, is_input, &mut buf)
                    .map(|i| i.channel_count as usize)
                    .unwrap_or(2)
            };
            (count(true), count(false))
        }
        None => (2, 2),
    };
    if out_channels == 0 {
        return Err(PluginError::Plugin("plugin has no audio output".into()));
    }
    let in_channels = in_channels.clamp(0, 2);
    let out_channels = out_channels.clamp(1, 2);

    let configuration = PluginAudioConfiguration {
        sample_rate: config.sample_rate,
        min_frames_count: 1,
        max_frames_count: config.max_block_size,
    };
    let stopped = instance
        .activate(|_, _| (), configuration)
        .map_err(|e| PluginError::Plugin(format!("activation failed: {e}")))?;
    let processor = stopped
        .start_processing()
        .map_err(|_| PluginError::Plugin("start_processing failed".into()))?;

    let latency = Arc::new(AtomicU32::new(0));
    let mut control = ClapControl {
        instance,
        descriptor,
        state_ext,
        params_ext,
        latency_ext,
        gui_ext,
        #[cfg(windows)]
        editor: None,
        inbox: Arc::new(ParamInbox::new([])),
        latency: Arc::clone(&latency),
    };
    let params = control.params();
    control.inbox = Arc::new(ParamInbox::new(params.iter().map(|p| p.id)));
    control.refresh_latency();

    let max = config.max_block_size as usize;
    let proc = ClapProcessor {
        processor,
        in_ports: AudioPorts::with_capacity(2, 1),
        out_ports: AudioPorts::with_capacity(2, 1),
        in_channels,
        out_channels,
        in_buf: [vec![0.0; max], vec![0.0; max]],
        out_buf: [vec![0.0; max], vec![0.0; max]],
        events: EventBuffer::with_capacity(MAX_PARAM_EVENTS * 2),
        inbox: Arc::clone(&control.inbox),
        latency,
        max_block: max,
        steady_time: 0,
        failed: false,
    };
    Ok((control, proc))
}

impl ClapControl {
    /// Descriptor this instance was created from.
    pub fn descriptor(&self) -> &PluginDescriptor {
        &self.descriptor
    }

    /// Re-read the plugin's reported latency. Returns the new value.
    pub fn refresh_latency(&mut self) -> u32 {
        let value = match self.latency_ext {
            Some(ext) => ext.get(&self.instance.plugin_handle()),
            None => 0,
        };
        self.latency.store(value, Ordering::Relaxed);
        value
    }

    /// Latency in samples as last read.
    pub fn latency_samples(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    /// All parameters the plugin exposes.
    pub fn params(&mut self) -> Vec<ParamInfo> {
        let Some(ext) = self.params_ext else {
            return Vec::new();
        };
        let handle = self.instance.plugin_handle();
        let mut buffer = ParamInfoBuffer::new();
        let count = ext.count(&handle);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let Some(info) = ext.get_info(&handle, i, &mut buffer) else {
                continue;
            };
            let flags = info.flags;
            out.push(ParamInfo {
                id: info.id.get(),
                name: lossy(info.name),
                group: lossy(info.module),
                units: String::new(),
                min: info.min_value,
                max: info.max_value,
                default: info.default_value,
                step_count: if flags.contains(ParamInfoFlags::IS_STEPPED) {
                    (info.max_value - info.min_value).round().max(0.0) as u32
                } else {
                    0
                },
                automatable: flags.contains(ParamInfoFlags::IS_AUTOMATABLE),
                hidden: flags.contains(ParamInfoFlags::IS_HIDDEN),
                read_only: flags.contains(ParamInfoFlags::IS_READONLY),
                is_bypass: flags.contains(ParamInfoFlags::IS_BYPASS),
            });
        }
        out
    }

    /// Current plain value of a parameter.
    pub fn param_value(&mut self, id: u32) -> Option<f64> {
        let ext = self.params_ext?;
        let id = ClapId::from_raw(id)?;
        ext.get_value(&self.instance.plugin_handle(), id)
    }

    /// Queue a plain value for the next processed block. Wait-free.
    pub fn set_param(&self, id: u32, value: f64) -> bool {
        self.inbox.set(id, value)
    }

    /// Serialize the plugin state.
    pub fn save_state(&mut self) -> Result<Vec<u8>> {
        let ext = self
            .state_ext
            .ok_or_else(|| PluginError::Unsupported("plugin has no state extension".into()))?;
        let mut out = Vec::new();
        ext.save(&self.instance.plugin_handle(), &mut out)
            .map_err(|e| PluginError::Plugin(e.to_string()))?;
        Ok(out)
    }

    /// Restore a state produced by [`save_state`](Self::save_state).
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        let ext = self
            .state_ext
            .ok_or_else(|| PluginError::Unsupported("plugin has no state extension".into()))?;
        ext.load(&self.instance.plugin_handle(), &mut Cursor::new(bytes))
            .map_err(|e| PluginError::Plugin(e.to_string()))
    }

    /// True once if the plugin asked to be restarted (re-activated), for
    /// example after a latency change. The host should rebuild the instance.
    pub fn take_restart_request(&self) -> bool {
        self.instance
            .access_shared_handler(|s| s.restart.swap(false, Ordering::AcqRel))
    }

    /// True once if the plugin reported that its latency changed.
    pub fn take_latency_changed(&self) -> bool {
        self.instance
            .access_shared_handler(|s| s.latency_changed.swap(false, Ordering::AcqRel))
    }

    /// True once if the plugin marked its state dirty.
    pub fn take_state_dirty(&self) -> bool {
        self.instance
            .access_shared_handler(|s| s.state_dirty.swap(false, Ordering::AcqRel))
    }

    /// True when the plugin offers an editor this platform can show.
    pub fn has_editor(&mut self) -> bool {
        self.has_editor_impl()
    }

    /// True while the editor window is open (false once the user closed it).
    pub fn editor_is_open(&self) -> bool {
        self.editor_is_open_impl()
    }

    /// Open the editor window, or bring it to the front when already open.
    /// Call on the thread that owns this control; that thread must pump window messages.
    pub fn open_editor(&mut self, title: &str) -> Result<()> {
        self.open_editor_impl(title)
    }

    /// Close the editor window if open.
    pub fn close_editor(&mut self) {
        self.close_editor_impl();
    }

    /// Service editor events: resizes and user close. Call regularly from the UI loop.
    pub fn idle(&mut self) {
        self.idle_impl();
    }

    /// Stop processing, deactivate, and destroy the plugin.
    pub fn close(mut self, processor: ClapProcessor) {
        self.close_editor_impl();
        let stopped = processor.processor.stop_processing();
        self.instance.deactivate(stopped);
    }
}

impl InsertProcessor for ClapProcessor {
    fn process(&mut self, channels: &mut [&mut [f32]; 2]) {
        if self.failed {
            return;
        }
        let len = channels[0].len().min(channels[1].len());
        let (left, right) = channels.split_at_mut(1);
        let (left, right) = (&mut *left[0], &mut *right[0]);
        for (off, n) in chunks(len, self.max_block) {
            let l = &mut left[off..off + n];
            let r = &mut right[off..off + n];
            if !self.process_chunk(l, r) {
                self.failed = true;
                return;
            }
        }
    }

    fn latency_samples(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    fn reset(&mut self) {
        self.processor.reset();
    }
}

impl ClapProcessor {
    /// True when the plugin returned an error and is now bypassed.
    pub fn has_failed(&self) -> bool {
        self.failed
    }

    fn process_chunk(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        let n = l.len();
        // Stage input so the plugin never aliases the caller's buffers.
        match self.in_channels {
            0 => {}
            1 => {
                for i in 0..n {
                    self.in_buf[0][i] = 0.5 * (l[i] + r[i]);
                }
            }
            _ => {
                self.in_buf[0][..n].copy_from_slice(l);
                self.in_buf[1][..n].copy_from_slice(r);
            }
        }

        self.events.clear();
        {
            let events = &mut self.events;
            self.inbox.drain(MAX_PARAM_EVENTS, |id, value| {
                if let Some(id) = ClapId::from_raw(id) {
                    events.push(&ParamValueEvent::new(0, id, Pckn::match_all(), value));
                }
            });
        }

        let [in0, in1] = &mut self.in_buf;
        let [out0, out1] = &mut self.out_buf;
        let in_slices: [&mut [f32]; 2] = [&mut in0[..n], &mut in1[..n]];
        let out_slices: [&mut [f32]; 2] = [&mut out0[..n], &mut out1[..n]];

        let in_count = self.in_channels;
        let out_count = self.out_channels;
        let input_audio = self.in_ports.with_input_buffers(if in_count == 0 {
            None
        } else {
            Some(AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_input_only(
                    in_slices
                        .into_iter()
                        .take(in_count)
                        .map(InputChannel::variable),
                ),
            })
        });
        let mut output_audio = self.out_ports.with_output_buffers([AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(out_slices.into_iter().take(out_count)),
        }]);

        let input_events = self.events.as_input();
        let mut output_events = OutputEvents::void();
        let result = self.processor.process(
            &input_audio,
            &mut output_audio,
            &input_events,
            &mut output_events,
            Some(self.steady_time),
            None,
        );
        self.steady_time += n as u64;
        if result.is_err() {
            return false;
        }

        l.copy_from_slice(&self.out_buf[0][..n]);
        if out_count == 1 {
            r.copy_from_slice(&self.out_buf[0][..n]);
        } else {
            r.copy_from_slice(&self.out_buf[1][..n]);
        }
        true
    }
}
