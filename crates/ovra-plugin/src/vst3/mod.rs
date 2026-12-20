//! VST3 hosting on top of the raw `vst3` COM bindings.
//!
//! Like [`crate::clap`], [`load`] returns a [`Vst3Control`] for the control
//! thread and a [`Vst3Processor`] for the audio thread. Editor windows are in the `editor` module. `IMessage`/`IAttributeList`,
//! MIDI events, and sidechain buses are not implemented yet.

// Enum constants are `c_int` on Windows and `c_uint` elsewhere, so the `as i32`
// casts are required on Linux and flagged as redundant on Windows.
#![allow(clippy::unnecessary_cast)]

mod editor;
mod host;
mod module;

pub use module::{tuid_from_hex, tuid_to_hex};

use crate::descriptor::PluginDescriptor;
use crate::error::{PluginError, Result};
use crate::params::{ParamInbox, ParamInfo};
use crate::processor::{chunks, InsertProcessor, ProcessConfig};
use host::{ComponentHandler, EmptyEvents, HostApp, MemStream, ParamChanges};
use module::{utf16_string, Module};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, BusDirections_, IAudioProcessor, IAudioProcessorTrait,
    IComponent, IComponentHandler, IComponentTrait, IConnectionPoint, IConnectionPointTrait,
    IEditController, IEditControllerTrait, MediaTypes_, ParameterInfo,
    ParameterInfo_::ParameterFlags_, ProcessContext, ProcessContext_::StatesAndFlags_, ProcessData,
    ProcessModes_, ProcessSetup, RestartFlags_, SpeakerArr, SymbolicSampleSizes_,
};
use vst3::Steinberg::{kResultOk, FUnknown, IBStream, IPluginBaseTrait, IPluginFactoryTrait, TUID};
use vst3::{ComPtr, ComWrapper, Interface};

/// Largest number of parameter changes delivered to a plugin per block.
const MAX_PARAM_CHANGES: usize = 128;
/// Magic header of the blob produced by [`Vst3Control::save_state`].
const STATE_MAGIC: &[u8; 4] = b"OVR3";

/// List the audio classes inside a `.vst3` file by loading it.
///
/// This executes plugin code: run it through the out-of-process scanner.
pub fn scan_file(path: &Path) -> Result<Vec<PluginDescriptor>> {
    Ok(Module::load(path)?.descriptors())
}

/// Everything that must stay alive, and be torn down in order, per plugin.
struct Inner {
    // Field order matters: COM pointers drop before `module` unloads the code.
    audio: ComPtr<IAudioProcessor>,
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    controller_separate: bool,
    comp_conn: Option<ComPtr<IConnectionPoint>>,
    ctrl_conn: Option<ComPtr<IConnectionPoint>>,
    handler: ComWrapper<ComponentHandler>,
    _host: ComWrapper<HostApp>,
    processing: AtomicBool,
    module: Module,
}

// SAFETY: COM interface pointers are not auto-Send, but VST3 allows a component to
// be driven from different threads as long as calls obey the documented thread
// model, which `Vst3Control` (control thread) and `Vst3Processor` (audio thread)
// follow. The host objects inside `handler` and `host` are only touched through
// atomics or from the control thread.
unsafe impl Send for Inner {}
// SAFETY: see above; shared access is limited to the documented thread-safe calls.
unsafe impl Sync for Inner {}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: tearing down in the order mandated by the VST3 lifecycle; every
        // pointer is still valid because fields drop after this body.
        unsafe {
            if self.processing.swap(false, Ordering::AcqRel) {
                self.audio.setProcessing(0);
            }
            self.component.setActive(0);
            if let (Some(a), Some(b)) = (&self.comp_conn, &self.ctrl_conn) {
                a.disconnect(b.as_ptr());
                b.disconnect(a.as_ptr());
            }
            if let Some(c) = &self.controller {
                c.setComponentHandler(std::ptr::null_mut());
                if self.controller_separate {
                    c.terminate();
                }
            }
            self.component.terminate();
        }
        let _ = &self.module;
    }
}

/// Control-thread half of a hosted VST3 plugin.
pub struct Vst3Control {
    // Declared first so the editor is torn down before the plugin.
    #[cfg(windows)]
    editor: Option<editor::Vst3Editor>,
    inner: Arc<Inner>,
    descriptor: PluginDescriptor,
    inbox: Arc<ParamInbox>,
    latency: Arc<AtomicU32>,
}

impl std::fmt::Debug for Vst3Control {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst3Control")
            .field("plugin", &self.descriptor.name)
            .finish_non_exhaustive()
    }
}

/// Audio-thread half of a hosted VST3 plugin.
pub struct Vst3Processor {
    inner: Arc<Inner>,
    latency: Arc<AtomicU32>,
    inbox: Arc<ParamInbox>,
    in_changes: ComWrapper<ParamChanges>,
    out_changes: ComWrapper<ParamChanges>,
    in_events: ComWrapper<EmptyEvents>,
    out_events: ComWrapper<EmptyEvents>,
    context: ProcessContext,
    in_buses: Vec<AudioBusBuffers>,
    out_buses: Vec<AudioBusBuffers>,
    in_ptrs: [*mut f32; 2],
    out_ptrs: [*mut f32; 2],
    in_buf: [Vec<f32>; 2],
    out_buf: [Vec<f32>; 2],
    in_channels: usize,
    out_channels: usize,
    max_block: usize,
    failed: bool,
}

impl std::fmt::Debug for Vst3Processor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vst3Processor")
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

// SAFETY: the raw pointers point into `in_buf`/`out_buf` owned by the same struct
// (heap allocations that do not move), and the COM objects are used from one
// thread at a time. `Inner` is Send + Sync.
unsafe impl Send for Vst3Processor {}

fn fail(msg: impl Into<String>) -> PluginError {
    PluginError::Plugin(msg.into())
}

fn check(result: i32, what: &str) -> Result<()> {
    if result == kResultOk {
        Ok(())
    } else {
        Err(fail(format!("{what} failed (code {result:#x})")))
    }
}

/// Create an instance of `cid` as interface `I`.
///
/// # Safety
/// `factory` must be a live factory and `cid` a class id it owns.
unsafe fn create<I: Interface>(module: &Module, cid: &TUID) -> Option<ComPtr<I>> {
    let mut obj: *mut c_void = std::ptr::null_mut();
    // SAFETY: caller contract; `obj` is a valid out pointer.
    let r = unsafe {
        module
            .factory()
            .createInstance(cid.as_ptr(), Module::iid_of::<I>(), &mut obj)
    };
    if r != kResultOk {
        return None;
    }
    // SAFETY: on success the plugin returns one owned reference.
    unsafe { ComPtr::from_raw(obj.cast::<I>()) }
}

/// Load `descriptor.path`, create its class, configure stereo 32-bit processing,
/// and activate it. Must run on the control thread.
pub fn load(
    descriptor: &PluginDescriptor,
    config: ProcessConfig,
) -> Result<(Vst3Control, Vst3Processor)> {
    let module = Module::load(&descriptor.path)?;
    let cid = module
        .find_class(&descriptor.id)
        .ok_or_else(|| PluginError::NotFound(descriptor.id.clone()))?;

    let host = ComWrapper::new(HostApp);
    let host_ptr: *mut FUnknown = host
        .as_com_ref::<vst3::Steinberg::Vst::IHostApplication>()
        .ok_or_else(|| fail("host application interface"))?
        .as_ptr()
        .cast();

    // Hand the host context to factories that accept one (IPluginFactory3).
    // SAFETY: plain COM calls on live objects.
    unsafe {
        if let Some(f3) = module.factory().cast::<vst3::Steinberg::IPluginFactory3>() {
            use vst3::Steinberg::IPluginFactory3Trait;
            f3.setHostContext(host_ptr);
        }
    }

    // SAFETY: `cid` came from this module's factory.
    let component = unsafe { create::<IComponent>(&module, &cid) }
        .ok_or_else(|| fail("could not create IComponent"))?;
    // SAFETY: `host_ptr` stays alive in `Inner::host` for the plugin's lifetime.
    check(
        unsafe { component.initialize(host_ptr) },
        "component initialize",
    )?;

    let built = build(&module, &component, host_ptr, &config);
    let (audio, controller, controller_separate, comp_conn, ctrl_conn, buses) = match built {
        Ok(v) => v,
        Err(e) => {
            // SAFETY: undo `initialize` on the failure path.
            unsafe { component.terminate() };
            return Err(e);
        }
    };

    let inbox = Arc::new(ParamInbox::new(controller.as_ref().map_or_else(
        Vec::new,
        |c| {
            // SAFETY: controller is initialized.
            unsafe { parameter_infos(c) }.iter().map(|p| p.id).collect()
        },
    )));
    let handler = ComWrapper::new(ComponentHandler::new(Arc::clone(&inbox)));
    if let Some(c) = &controller {
        if let Some(h) = handler.as_com_ref::<IComponentHandler>() {
            // SAFETY: handler lives in `Inner` until after the controller is released.
            unsafe { c.setComponentHandler(h.as_ptr()) };
        }
    }

    let inner = Arc::new(Inner {
        audio,
        component,
        controller,
        controller_separate,
        comp_conn,
        ctrl_conn,
        handler,
        _host: host,
        processing: AtomicBool::new(false),
        module,
    });

    // SAFETY: activation sequence per the VST3 spec.
    unsafe {
        check(inner.component.setActive(1), "setActive")?;
        // Some plugins answer kNotImplemented here yet process fine, so the result is
        // not treated as fatal; the flag only controls the teardown call.
        let ok = inner.audio.setProcessing(1) == kResultOk;
        inner.processing.store(ok, Ordering::Release);
    }

    // SAFETY: plain query.
    let latency = Arc::new(AtomicU32::new(unsafe { inner.audio.getLatencySamples() }));

    let max = config.max_block_size as usize;
    let mut in_buf = [vec![0.0f32; max], vec![0.0f32; max]];
    let mut out_buf = [vec![0.0f32; max], vec![0.0f32; max]];
    let in_ptrs = [in_buf[0].as_mut_ptr(), in_buf[1].as_mut_ptr()];
    let out_ptrs = [out_buf[0].as_mut_ptr(), out_buf[1].as_mut_ptr()];

    // SAFETY: zero is a valid bit pattern for these plain C structs.
    let mut context: ProcessContext = unsafe { std::mem::zeroed() };
    context.state = (StatesAndFlags_::kPlaying | StatesAndFlags_::kContTimeValid) as u32;
    context.sampleRate = config.sample_rate;
    context.tempo = 120.0;
    context.timeSigNumerator = 4;
    context.timeSigDenominator = 4;

    let mk_buses = |count: i32, active: usize| -> Vec<AudioBusBuffers> {
        (0..count.max(0) as usize)
            .map(|i| AudioBusBuffers {
                numChannels: if i == 0 { active as i32 } else { 0 },
                silenceFlags: 0,
                __field0: AudioBusBuffers__type0 {
                    channelBuffers32: std::ptr::null_mut(),
                },
            })
            .collect()
    };

    let processor = Vst3Processor {
        inner: Arc::clone(&inner),
        latency: Arc::clone(&latency),
        inbox: Arc::clone(&inbox),
        in_changes: ComWrapper::new(ParamChanges::new(MAX_PARAM_CHANGES)),
        out_changes: ComWrapper::new(ParamChanges::new(MAX_PARAM_CHANGES)),
        in_events: ComWrapper::new(EmptyEvents),
        out_events: ComWrapper::new(EmptyEvents),
        context,
        in_buses: mk_buses(buses.in_count, buses.in_channels),
        out_buses: mk_buses(buses.out_count, buses.out_channels),
        in_ptrs,
        out_ptrs,
        in_buf,
        out_buf,
        in_channels: buses.in_channels,
        out_channels: buses.out_channels,
        max_block: max,
        failed: false,
    };
    let control = Vst3Control {
        #[cfg(windows)]
        editor: None,
        inner,
        descriptor: descriptor.clone(),
        inbox,
        latency,
    };
    Ok((control, processor))
}

struct BusLayout {
    in_count: i32,
    out_count: i32,
    in_channels: usize,
    out_channels: usize,
}

type Built = (
    ComPtr<IAudioProcessor>,
    Option<ComPtr<IEditController>>,
    bool,
    Option<ComPtr<IConnectionPoint>>,
    Option<ComPtr<IConnectionPoint>>,
    BusLayout,
);

/// Steps between `initialize` and `setActive`: processor, controller, buses, setup.
fn build(
    module: &Module,
    component: &ComPtr<IComponent>,
    host_ptr: *mut FUnknown,
    config: &ProcessConfig,
) -> Result<Built> {
    let audio = component
        .cast::<IAudioProcessor>()
        .ok_or_else(|| fail("component has no IAudioProcessor"))?;

    // SAFETY: COM calls on live, initialized objects with valid arguments.
    unsafe {
        // Controller: same object, or a separate class.
        let mut controller = component.cast::<IEditController>();
        let mut separate = false;
        if controller.is_none() {
            let mut ctrl_cid: TUID = [0; 16];
            if component.getControllerClassId(&mut ctrl_cid) == kResultOk {
                if let Some(c) = create::<IEditController>(module, &ctrl_cid) {
                    if c.initialize(host_ptr) == kResultOk {
                        controller = Some(c);
                        separate = true;
                    }
                }
            }
        }
        let (mut comp_conn, mut ctrl_conn) = (None, None);
        if separate {
            if let (Some(a), Some(b)) = (
                component.cast::<IConnectionPoint>(),
                controller
                    .as_ref()
                    .and_then(|c| c.cast::<IConnectionPoint>()),
            ) {
                a.connect(b.as_ptr());
                b.connect(a.as_ptr());
                comp_conn = Some(a);
                ctrl_conn = Some(b);
            }
        }

        if audio.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as i32) != kResultOk {
            return Err(fail("plugin cannot process 32-bit float audio"));
        }

        let kaudio = MediaTypes_::kAudio as i32;
        let in_count = component.getBusCount(kaudio, BusDirections_::kInput as i32);
        let out_count = component.getBusCount(kaudio, BusDirections_::kOutput as i32);
        if out_count < 1 {
            return Err(fail("plugin has no audio output bus"));
        }

        // Main bus stereo; other buses keep their own arrangement but stay inactive.
        let arrangement_of = |dir: i32, index: i32| -> u64 {
            let mut arr: u64 = 0;
            if audio.getBusArrangement(dir, index, &mut arr) == kResultOk {
                arr
            } else {
                SpeakerArr::kStereo
            }
        };
        let mut ins: Vec<u64> = (0..in_count)
            .map(|i| arrangement_of(BusDirections_::kInput as i32, i))
            .collect();
        let mut outs: Vec<u64> = (0..out_count)
            .map(|i| arrangement_of(BusDirections_::kOutput as i32, i))
            .collect();
        if let Some(a) = ins.first_mut() {
            *a = SpeakerArr::kStereo;
        }
        outs[0] = SpeakerArr::kStereo;
        // Failure is acceptable: the plugin keeps its own arrangement, read back below.
        audio.setBusArrangements(ins.as_mut_ptr(), in_count, outs.as_mut_ptr(), out_count);

        let channels_of = |arr: u64| -> usize {
            if arr == SpeakerArr::kMono {
                1
            } else if arr == SpeakerArr::kStereo {
                2
            } else {
                0
            }
        };
        let mut in_channels = 0;
        if in_count > 0 {
            in_channels = channels_of(arrangement_of(BusDirections_::kInput as i32, 0));
            if in_channels == 0 {
                return Err(fail("main input bus is neither mono nor stereo"));
            }
        }
        let out_channels = channels_of(arrangement_of(BusDirections_::kOutput as i32, 0));
        if out_channels == 0 {
            return Err(fail("main output bus is neither mono nor stereo"));
        }

        for i in 0..in_count {
            component.activateBus(kaudio, BusDirections_::kInput as i32, i, (i == 0) as u8);
        }
        for i in 0..out_count {
            component.activateBus(kaudio, BusDirections_::kOutput as i32, i, (i == 0) as u8);
        }

        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            maxSamplesPerBlock: config.max_block_size as i32,
            sampleRate: config.sample_rate,
        };
        check(audio.setupProcessing(&mut setup), "setupProcessing")?;

        Ok((
            audio,
            controller,
            separate,
            comp_conn,
            ctrl_conn,
            BusLayout {
                in_count,
                out_count,
                in_channels,
                out_channels,
            },
        ))
    }
}

/// Read every parameter of an initialized controller.
///
/// # Safety
/// `controller` must be initialized; call on the control thread.
unsafe fn parameter_infos(controller: &ComPtr<IEditController>) -> Vec<ParamInfo> {
    // SAFETY: caller contract; `info` is a zeroed plain C struct.
    unsafe {
        let count = controller.getParameterCount();
        let mut out = Vec::with_capacity(count.max(0) as usize);
        for i in 0..count {
            let mut info: ParameterInfo = std::mem::zeroed();
            if controller.getParameterInfo(i, &mut info) != kResultOk {
                continue;
            }
            let flags = info.flags;
            let has = |f: i32| flags & f != 0;
            out.push(ParamInfo {
                id: info.id,
                name: utf16_string(&info.title),
                group: if info.unitId == 0 {
                    String::new()
                } else {
                    format!("unit {}", info.unitId)
                },
                units: utf16_string(&info.units),
                min: 0.0,
                max: 1.0,
                default: info.defaultNormalizedValue,
                step_count: info.stepCount.max(0) as u32,
                automatable: has(ParameterFlags_::kCanAutomate),
                hidden: has(ParameterFlags_::kIsHidden),
                read_only: has(ParameterFlags_::kIsReadOnly),
                is_bypass: has(ParameterFlags_::kIsBypass),
            });
        }
        out
    }
}

impl Vst3Control {
    /// Descriptor this instance was created from.
    pub fn descriptor(&self) -> &PluginDescriptor {
        &self.descriptor
    }

    /// Latency in samples as last read from the plugin.
    pub fn latency_samples(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    /// Re-read `getLatencySamples`. Plugins announce changes through
    /// `restartComponent`, see [`take_restart_flags`](Self::take_restart_flags).
    pub fn refresh_latency(&self) -> u32 {
        // SAFETY: simple query on a live processor.
        let v = unsafe { self.inner.audio.getLatencySamples() };
        self.latency.store(v, Ordering::Relaxed);
        v
    }

    /// Accumulated `IComponentHandler::restartComponent` flags since the last
    /// call (see `RestartFlags_`; `kLatencyChanged` is 8).
    pub fn take_restart_flags(&self) -> u32 {
        self.inner.handler.take_restart_flags()
    }

    /// Whether the last [`take_restart_flags`](Self::take_restart_flags) value
    /// contains a latency change.
    pub fn restart_flags_include_latency(flags: u32) -> bool {
        flags & RestartFlags_::kLatencyChanged as u32 != 0
    }

    /// All parameters (normalized `0..=1`).
    pub fn params(&mut self) -> Vec<ParamInfo> {
        match &self.inner.controller {
            // SAFETY: controller is initialized; we are on the control thread.
            Some(c) => unsafe { parameter_infos(c) },
            None => Vec::new(),
        }
    }

    /// Current normalized value of a parameter.
    pub fn param_value(&mut self, id: u32) -> Option<f64> {
        let c = self.inner.controller.as_ref()?;
        // SAFETY: simple query on an initialized controller.
        Some(unsafe { c.getParamNormalized(id) })
    }

    /// Queue a normalized value for the next processed block. Wait-free.
    pub fn set_param(&self, id: u32, value: f64) -> bool {
        let value = value.clamp(0.0, 1.0);
        let known = self.inbox.set(id, value);
        if known {
            if let Some(c) = &self.inner.controller {
                // SAFETY: keeps the controller's own model in sync; control thread.
                unsafe { c.setParamNormalized(id, value) };
            }
        }
        known
    }

    /// Serialize component and controller state into one blob.
    pub fn save_state(&mut self) -> Result<Vec<u8>> {
        let comp = ComWrapper::new(MemStream::default());
        let comp_ptr = comp
            .as_com_ref::<IBStream>()
            .ok_or_else(|| fail("stream"))?
            .as_ptr();
        // SAFETY: stream outlives the call.
        check(
            unsafe { self.inner.component.getState(comp_ptr) },
            "getState",
        )?;

        let ctrl = ComWrapper::new(MemStream::default());
        if let Some(c) = &self.inner.controller {
            if self.inner.controller_separate {
                let p = ctrl
                    .as_com_ref::<IBStream>()
                    .ok_or_else(|| fail("stream"))?
                    .as_ptr();
                // SAFETY: stream outlives the call. A failure just means no controller state.
                let _ = unsafe { c.getState(p) };
            }
        }
        let (a, b) = (comp.bytes(), ctrl.bytes());
        let mut out = Vec::with_capacity(4 + 8 + a.len() + b.len());
        out.extend_from_slice(STATE_MAGIC);
        out.extend_from_slice(&(a.len() as u32).to_le_bytes());
        out.extend_from_slice(&a);
        out.extend_from_slice(&(b.len() as u32).to_le_bytes());
        out.extend_from_slice(&b);
        Ok(out)
    }

    /// Restore a blob produced by [`save_state`](Self::save_state).
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<()> {
        let (comp, ctrl) = split_state(bytes).ok_or_else(|| fail("invalid state blob"))?;
        let comp_stream = ComWrapper::new(MemStream::with_data(comp.to_vec()));
        let comp_ptr = comp_stream
            .as_com_ref::<IBStream>()
            .ok_or_else(|| fail("stream"))?
            .as_ptr();
        // SAFETY: stream outlives the calls; control thread.
        check(
            unsafe { self.inner.component.setState(comp_ptr) },
            "setState",
        )?;
        if let Some(c) = &self.inner.controller {
            // SAFETY: as above. Controllers may reject the notification harmlessly.
            unsafe {
                let rewind = ComWrapper::new(MemStream::with_data(comp.to_vec()));
                if let Some(r) = rewind.as_com_ref::<IBStream>() {
                    c.setComponentState(r.as_ptr());
                }
                if self.inner.controller_separate && !ctrl.is_empty() {
                    let s = ComWrapper::new(MemStream::with_data(ctrl.to_vec()));
                    if let Some(r) = s.as_com_ref::<IBStream>() {
                        c.setState(r.as_ptr());
                    }
                }
            }
            // Controller values may have changed: push them to the processor.
            let infos = unsafe { parameter_infos(c) };
            for p in infos {
                // SAFETY: simple query.
                let v = unsafe { c.getParamNormalized(p.id) };
                self.inbox.set(p.id, v);
            }
        }
        Ok(())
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

    /// Stop and destroy the plugin. `processor` must be its audio half.
    pub fn close(self, processor: Vst3Processor) {
        drop(processor);
        drop(self);
    }
}

fn split_state(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let rest = bytes.strip_prefix(STATE_MAGIC)?;
    let (len, rest) = rest.split_first_chunk::<4>()?;
    let n = u32::from_le_bytes(*len) as usize;
    if rest.len() < n {
        return None;
    }
    let (comp, rest) = rest.split_at(n);
    let (len, rest) = rest.split_first_chunk::<4>()?;
    let m = u32::from_le_bytes(*len) as usize;
    if rest.len() < m {
        return None;
    }
    Some((comp, &rest[..m]))
}

impl InsertProcessor for Vst3Processor {
    fn process(&mut self, channels: &mut [&mut [f32]; 2]) {
        if self.failed {
            return;
        }
        let len = channels[0].len().min(channels[1].len());
        let (left, right) = channels.split_at_mut(1);
        let (left, right) = (&mut *left[0], &mut *right[0]);
        for (off, n) in chunks(len, self.max_block) {
            if !self.process_chunk(&mut left[off..off + n], &mut right[off..off + n]) {
                self.failed = true;
                return;
            }
        }
    }

    fn latency_samples(&self) -> u32 {
        self.latency.load(Ordering::Relaxed)
    }

    fn reset(&mut self) {
        // VST3 has no reset call: toggling processing flushes tails.
        // SAFETY: valid processor; called from the audio thread owner.
        unsafe {
            self.inner.audio.setProcessing(0);
            self.inner.audio.setProcessing(1);
        }
    }
}

impl Vst3Processor {
    /// True when the plugin returned an error and is now bypassed.
    pub fn has_failed(&self) -> bool {
        self.failed
    }

    fn process_chunk(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        let n = l.len();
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

        self.in_changes.clear();
        self.out_changes.clear();
        {
            let changes = &*self.in_changes;
            self.inbox.drain(MAX_PARAM_CHANGES, |id, v| {
                changes.push(id, v);
            });
        }

        if let Some(b) = self.in_buses.first_mut() {
            b.numChannels = self.in_channels as i32;
            b.__field0.channelBuffers32 = self.in_ptrs.as_mut_ptr();
        }
        if let Some(b) = self.out_buses.first_mut() {
            b.numChannels = self.out_channels as i32;
            b.__field0.channelBuffers32 = self.out_ptrs.as_mut_ptr();
            b.silenceFlags = 0;
        }

        let (Some(pc_in), Some(pc_out), Some(ev_in), Some(ev_out)) = (
            self.in_changes
                .as_com_ref::<vst3::Steinberg::Vst::IParameterChanges>(),
            self.out_changes
                .as_com_ref::<vst3::Steinberg::Vst::IParameterChanges>(),
            self.in_events
                .as_com_ref::<vst3::Steinberg::Vst::IEventList>(),
            self.out_events
                .as_com_ref::<vst3::Steinberg::Vst::IEventList>(),
        ) else {
            return false;
        };

        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: n as i32,
            numInputs: if self.in_channels == 0 {
                0
            } else {
                self.in_buses.len() as i32
            },
            numOutputs: self.out_buses.len() as i32,
            inputs: self.in_buses.as_mut_ptr(),
            outputs: self.out_buses.as_mut_ptr(),
            inputParameterChanges: pc_in.as_ptr(),
            outputParameterChanges: pc_out.as_ptr(),
            inputEvents: ev_in.as_ptr(),
            outputEvents: ev_out.as_ptr(),
            processContext: &mut self.context,
        };
        // SAFETY: `data` points at buffers owned by `self` that hold at least `n`
        // samples per channel and stay untouched for the duration of the call.
        let result = unsafe { self.inner.audio.process(&mut data) };
        self.context.continousTimeSamples += n as i64;
        self.context.projectTimeSamples += n as i64;
        if result != kResultOk {
            return false;
        }

        l.copy_from_slice(&self.out_buf[0][..n]);
        if self.out_channels == 1 {
            r.copy_from_slice(&self.out_buf[0][..n]);
        } else {
            r.copy_from_slice(&self.out_buf[1][..n]);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_blob_roundtrip() {
        let mut blob = STATE_MAGIC.to_vec();
        blob.extend_from_slice(&3u32.to_le_bytes());
        blob.extend_from_slice(b"abc");
        blob.extend_from_slice(&2u32.to_le_bytes());
        blob.extend_from_slice(b"xy");
        assert_eq!(split_state(&blob), Some((&b"abc"[..], &b"xy"[..])));
        assert!(split_state(b"nope").is_none());
        assert!(split_state(&blob[..8]).is_none());
    }
}
