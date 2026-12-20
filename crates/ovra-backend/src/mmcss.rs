//! MMCSS registration and a cross-thread shutdown event (Windows only).
//!
//! This is the only module (besides `wasapi_backend`) that touches raw Win32
//! handles. Every `unsafe` block carries a SAFETY comment.

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
    CreateEventW, SetEvent, WaitForMultipleObjects, AVRT_PRIORITY_CRITICAL,
};

/// Registers the current thread with MMCSS ("Pro Audio", critical priority) and
/// reverts the registration on drop. Must be created and dropped on the same thread.
#[derive(Debug)]
pub struct MmcssGuard {
    handle: HANDLE,
}

impl MmcssGuard {
    /// Enters MMCSS. Returns `None` when the service refuses (stream still works).
    pub fn enter() -> Option<Self> {
        let mut task_index = 0u32;
        // SAFETY: `task_index` is a valid out pointer for the call; the task name
        // is a static, NUL-terminated wide string produced by `w!`.
        let handle =
            unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) }.ok()?;
        // SAFETY: `handle` was just returned by AvSetMmThreadCharacteristicsW.
        // A failure to raise the priority is not fatal: the class alone helps.
        let _ = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_CRITICAL) };
        Some(Self { handle })
    }
}

impl Drop for MmcssGuard {
    fn drop(&mut self) {
        // SAFETY: the handle came from AvSetMmThreadCharacteristicsW on this
        // thread and is reverted exactly once.
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.handle) };
    }
}

/// Manual-reset event used to wake a stream thread for shutdown.
#[derive(Debug)]
pub struct ShutdownEvent {
    handle: HANDLE,
}

// SAFETY: kernel event handles may be signalled and waited on from any thread.
unsafe impl Send for ShutdownEvent {}
// SAFETY: see above; all operations are thread-safe kernel calls.
unsafe impl Sync for ShutdownEvent {}

/// Outcome of [`ShutdownEvent::wait_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Woken {
    /// The shutdown event fired.
    Shutdown,
    /// The device event fired.
    Device,
    /// The timeout elapsed or the wait failed.
    Timeout,
}

impl ShutdownEvent {
    /// Creates an unsignalled event.
    pub fn new() -> windows::core::Result<Self> {
        // SAFETY: null security attributes and name are valid arguments.
        let handle = unsafe { CreateEventW(None, true, false, None)? };
        Ok(Self { handle })
    }

    /// Signals the event (idempotent).
    pub fn signal(&self) {
        // SAFETY: `handle` is a live event owned by `self`.
        let _ = unsafe { SetEvent(self.handle) };
    }

    /// Waits for shutdown or the given device event, up to `timeout_ms`.
    pub fn wait_with(&self, device_event: HANDLE, timeout_ms: u32) -> Woken {
        let handles = [self.handle, device_event];
        // SAFETY: both handles are valid for the duration of the call:
        // `self.handle` is owned by `self`, and the caller keeps the device
        // event (owned by wasapi's `Handle`) alive across the call.
        let r = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
        match r.0.wrapping_sub(WAIT_OBJECT_0.0) {
            0 => Woken::Shutdown,
            1 => Woken::Device,
            _ => Woken::Timeout,
        }
    }
}

impl Drop for ShutdownEvent {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by `self` and closed exactly once.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}
