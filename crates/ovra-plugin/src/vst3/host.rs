//! Host-side COM objects handed to VST3 plugins.
//!
//! None of these types is thread-safe by itself. The audio-thread objects
//! (`ParamChanges`, `EmptyEvents`) are only touched by the thread that calls
//! `process`; the others are used on the control thread or are made of atomics.

use crate::params::ParamInbox;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use vst3::Steinberg::Vst::{
    IComponentHandler, IComponentHandlerTrait, IEventList, IEventListTrait, IHostApplication,
    IHostApplicationTrait, IParamValueQueue, IParamValueQueueTrait, IParameterChanges,
    IParameterChangesTrait, ParamID, ParamValue, String128,
};
use vst3::Steinberg::{
    int32, int64, kInvalidArgument, kNotImplemented, kResultFalse, kResultOk, kResultTrue, tresult,
    IBStream, IBStreamTrait, IBStream_::IStreamSeekMode_, TUID,
};
use vst3::{Class, ComWrapper};

/// `IHostApplication`: only answers `getName`.
pub struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: the plugin passes a valid String128 buffer.
        let buf = unsafe { &mut *name };
        buf.fill(0);
        for (dst, src) in buf.iter_mut().zip("Ovra".encode_utf16()) {
            *dst = src;
        }
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        _cid: *mut TUID,
        _iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if !obj.is_null() {
            // SAFETY: `obj` is an out pointer provided by the plugin.
            unsafe { *obj = std::ptr::null_mut() };
        }
        // IMessage and IAttributeList are not implemented yet.
        kNotImplemented
    }
}

/// `IComponentHandler`: forwards edits to the audio thread and records restart requests.
pub struct ComponentHandler {
    inbox: Arc<ParamInbox>,
    restart_flags: AtomicU32,
}

impl ComponentHandler {
    /// New handler writing edits into `inbox`.
    pub fn new(inbox: Arc<ParamInbox>) -> Self {
        Self {
            inbox,
            restart_flags: AtomicU32::new(0),
        }
    }

    /// Accumulated `restartComponent` flags since the last call.
    pub fn take_restart_flags(&self) -> u32 {
        self.restart_flags.swap(0, Ordering::AcqRel)
    }
}

impl Class for ComponentHandler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for ComponentHandler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.inbox.set(id, value);
        kResultOk
    }

    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.restart_flags.fetch_or(flags as u32, Ordering::AcqRel);
        kResultOk
    }
}

/// In-memory `IBStream` used for state transfer.
#[derive(Default)]
pub struct MemStream {
    data: RefCell<Vec<u8>>,
    pos: Cell<usize>,
}

impl MemStream {
    /// Stream positioned at the start of `data`.
    pub fn with_data(data: Vec<u8>) -> Self {
        Self {
            data: RefCell::new(data),
            pos: Cell::new(0),
        }
    }

    /// Copy of the written bytes.
    pub fn bytes(&self) -> Vec<u8> {
        self.data.borrow().clone()
    }
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: int32, num_read: *mut int32) -> tresult {
        if buffer.is_null() || num_bytes < 0 {
            return kInvalidArgument;
        }
        let data = self.data.borrow();
        let pos = self.pos.get().min(data.len());
        let n = (num_bytes as usize).min(data.len() - pos);
        // SAFETY: `buffer` has room for `num_bytes >= n` bytes per the IBStream contract.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr().add(pos), buffer.cast::<u8>(), n) };
        self.pos.set(pos + n);
        if !num_read.is_null() {
            // SAFETY: valid out pointer from the caller.
            unsafe { *num_read = n as int32 };
        }
        kResultOk
    }

    unsafe fn write(
        &self,
        buffer: *mut c_void,
        num_bytes: int32,
        num_written: *mut int32,
    ) -> tresult {
        if buffer.is_null() || num_bytes < 0 {
            return kInvalidArgument;
        }
        let mut data = self.data.borrow_mut();
        let pos = self.pos.get();
        let n = num_bytes as usize;
        if data.len() < pos + n {
            data.resize(pos + n, 0);
        }
        // SAFETY: `buffer` holds `n` readable bytes per the IBStream contract.
        let src = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), n) };
        data[pos..pos + n].copy_from_slice(src);
        self.pos.set(pos + n);
        if !num_written.is_null() {
            // SAFETY: valid out pointer from the caller.
            unsafe { *num_written = n as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let len = self.data.borrow().len() as i64;
        let target = if mode == IStreamSeekMode_::kIBSeekSet as i32 {
            pos
        } else if mode == IStreamSeekMode_::kIBSeekCur as i32 {
            self.pos.get() as i64 + pos
        } else if mode == IStreamSeekMode_::kIBSeekEnd as i32 {
            len + pos
        } else {
            return kInvalidArgument;
        };
        if target < 0 {
            return kResultFalse;
        }
        self.pos.set(target as usize);
        if !result.is_null() {
            // SAFETY: valid out pointer from the caller.
            unsafe { *result = target };
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if pos.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: valid out pointer from the caller.
        unsafe { *pos = self.pos.get() as int64 };
        kResultOk
    }
}

/// One parameter queue holding at most one point (the last one written).
pub struct ParamQueue {
    id: Cell<u32>,
    offset: Cell<i32>,
    value: Cell<f64>,
    points: Cell<i32>,
}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.points.get()
    }

    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        if index != 0 || self.points.get() == 0 || offset.is_null() || value.is_null() {
            return kResultFalse;
        }
        // SAFETY: valid out pointers checked above.
        unsafe {
            *offset = self.offset.get();
            *value = self.value.get();
        }
        kResultOk
    }

    unsafe fn addPoint(&self, offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        self.offset.set(offset);
        self.value.set(value);
        self.points.set(1);
        if !index.is_null() {
            // SAFETY: valid out pointer from the caller.
            unsafe { *index = 0 };
        }
        kResultTrue
    }
}

/// Preallocated `IParameterChanges` with a fixed pool of queues.
pub struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    count: Cell<usize>,
}

impl ParamChanges {
    /// Pool able to carry `capacity` distinct parameters per block.
    pub fn new(capacity: usize) -> Self {
        let queues = (0..capacity)
            .map(|_| {
                ComWrapper::new(ParamQueue {
                    id: Cell::new(0),
                    offset: Cell::new(0),
                    value: Cell::new(0.0),
                    points: Cell::new(0),
                })
            })
            .collect();
        Self {
            queues,
            count: Cell::new(0),
        }
    }

    /// Drop all queued changes.
    pub fn clear(&self) {
        self.count.set(0);
    }

    /// Append one change at sample offset 0. Returns false when the pool is full.
    pub fn push(&self, id: u32, value: f64) -> bool {
        let n = self.count.get();
        let Some(q) = self.queues.get(n) else {
            return false;
        };
        q.id.set(id);
        q.offset.set(0);
        q.value.set(value);
        q.points.set(1);
        self.count.set(n + 1);
        true
    }
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.count.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= self.count.get() {
            return std::ptr::null_mut();
        }
        self.queues[index as usize]
            .as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut int32,
    ) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: non-null pointer to a ParamID provided by the plugin.
        let id = unsafe { *id };
        let n = self.count.get();
        // Reuse an existing queue for the same parameter.
        for i in 0..n {
            if self.queues[i].id.get() == id {
                if !index.is_null() {
                    // SAFETY: valid out pointer from the caller.
                    unsafe { *index = i as int32 };
                }
                return self.queues[i]
                    .as_com_ref::<IParamValueQueue>()
                    .map_or(std::ptr::null_mut(), |r| r.as_ptr());
            }
        }
        let Some(q) = self.queues.get(n) else {
            return std::ptr::null_mut();
        };
        q.id.set(id);
        q.points.set(0);
        self.count.set(n + 1);
        if !index.is_null() {
            // SAFETY: valid out pointer from the caller.
            unsafe { *index = n as int32 };
        }
        q.as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

/// `IEventList` that is always empty and discards additions.
pub struct EmptyEvents;

impl Class for EmptyEvents {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EmptyEvents {
    unsafe fn getEventCount(&self) -> int32 {
        0
    }

    unsafe fn getEvent(&self, _index: int32, _e: *mut vst3::Steinberg::Vst::Event) -> tresult {
        kResultFalse
    }

    unsafe fn addEvent(&self, _e: *mut vst3::Steinberg::Vst::Event) -> tresult {
        kResultTrue
    }
}
