//! Native window that hosts a plugin editor (Windows).
//!
//! The window is a plain top-level Win32 window created on the calling thread.
//! Whichever thread owns it must pump messages (winit's event loop does, and
//! so does a minimal `GetMessageW` loop). The window procedure only records
//! what happened in an [`EditorShared`]; the owner reads it from `idle()` and
//! finishes the work (detaching the plugin view, destroying the window) on its
//! own terms, so no plugin call ever happens inside the window procedure.

use crate::error::{PluginError, Result};
use std::cell::Cell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::Once;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_BTNFACE};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongPtrW,
    IsIconic, LoadCursorW, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, CS_DBLCLKS, CW_USEDEFAULT, GWLP_USERDATA, GWL_EXSTYLE, GWL_STYLE, IDC_ARROW,
    SIZE_MINIMIZED, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_SIZE, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

const CLASS_NAME: &str = "OvraPluginEditor";

/// State shared between the window procedure and the owner. Single thread.
#[derive(Default)]
pub(crate) struct EditorShared {
    /// The user pressed the close button.
    close_requested: Cell<bool>,
    /// Client size after a user resize, waiting to be forwarded to the plugin.
    pending_size: Cell<Option<(u32, u32)>>,
    /// Set while the host itself resizes the window, to ignore the echo.
    suppress: Cell<bool>,
    /// Raw window handle, or null once destroyed.
    hwnd: Cell<*mut c_void>,
    resizable: Cell<bool>,
}

impl EditorShared {
    /// Resize the client area to `width` x `height` pixels without
    /// reporting it as a user resize.
    pub(crate) fn set_client_size(&self, width: u32, height: u32) {
        let hwnd = self.hwnd.get();
        if hwnd.is_null() {
            return;
        }
        let hwnd = HWND(hwnd);
        let (w, h) = outer_size(hwnd, width, height);
        self.suppress.set(true);
        // SAFETY: `hwnd` is a live window owned by this thread.
        unsafe {
            let _ = SetWindowPos(hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER);
        }
        self.suppress.set(false);
    }

    /// True once the close button was pressed.
    pub(crate) fn close_requested(&self) -> bool {
        self.close_requested.get()
    }

    /// Latest user-chosen client size, once.
    pub(crate) fn take_pending_size(&self) -> Option<(u32, u32)> {
        self.pending_size.take()
    }
}

/// Outer window size for a client area of `width` x `height`.
fn outer_size(hwnd: HWND, width: u32, height: u32) -> (i32, i32) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    };
    // SAFETY: live window; the style queries and adjustment have no other requirements.
    unsafe {
        let style = WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32);
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        let _ = AdjustWindowRectEx(&mut rect, style, false, ex);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer was set from `Rc::as_ptr` and stays valid until the
    // owner clears it before dropping the `Rc`.
    let shared =
        unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const EditorShared).as_ref() };
    if let Some(shared) = shared {
        match msg {
            WM_CLOSE => {
                shared.close_requested.set(true);
                // SAFETY: live window on its own thread.
                unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                }
                return LRESULT(0);
            }
            WM_SIZE
                if !shared.suppress.get()
                    && wparam.0 as u32 != SIZE_MINIMIZED
                    && shared.resizable.get() =>
            {
                let w = (lparam.0 & 0xFFFF) as u32;
                let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                if w > 0 && h > 0 {
                    shared.pending_size.set(Some((w, h)));
                }
            }
            _ => {}
        }
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn register_class() -> Result<()> {
    static ONCE: Once = Once::new();
    static OK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    ONCE.call_once(|| {
        let name = wide(CLASS_NAME);
        // SAFETY: standard class registration; the name buffer outlives the call
        // and the class lives for the process.
        unsafe {
            let Ok(module) = GetModuleHandleW(PCWSTR::null()) else {
                return;
            };
            let class = WNDCLASSW {
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: HINSTANCE(module.0),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                lpszClassName: PCWSTR(name.leak().as_ptr()),
                ..Default::default()
            };
            OK.store(
                RegisterClassW(&class) != 0,
                std::sync::atomic::Ordering::Release,
            );
        }
    });
    if OK.load(std::sync::atomic::Ordering::Acquire) {
        Ok(())
    } else {
        Err(PluginError::Plugin(
            "could not register the editor window class".into(),
        ))
    }
}

/// A top-level window sized to a plugin editor. Destroyed on drop.
pub(crate) struct EditorWindow {
    shared: Rc<EditorShared>,
}

impl EditorWindow {
    /// Create a hidden window whose client area is `width` x `height` pixels.
    pub(crate) fn create(title: &str, width: u32, height: u32, resizable: bool) -> Result<Self> {
        register_class()?;
        let mut style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if resizable {
            style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        let class = wide(CLASS_NAME);
        let title = wide(title);
        let shared = Rc::new(EditorShared::default());
        shared.resizable.set(resizable);
        // SAFETY: plain Win32 calls with buffers that outlive them.
        let hwnd = unsafe {
            let _ = AdjustWindowRectEx(&mut rect, style, false, WINDOW_EX_STYLE(0));
            let module = GetModuleHandleW(PCWSTR::null())
                .map_err(|e| PluginError::Plugin(format!("module handle: {e}")))?;
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class.as_ptr()),
                PCWSTR(title.as_ptr()),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                rect.right - rect.left,
                rect.bottom - rect.top,
                None,
                None,
                Some(HINSTANCE(module.0)),
                None,
            )
            .map_err(|e| PluginError::Plugin(format!("could not create the editor window: {e}")))?
        };
        shared.hwnd.set(hwnd.0);
        // SAFETY: `Rc` keeps the pointee alive until `Drop` clears this slot.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&shared) as isize);
        }
        Ok(Self { shared })
    }

    /// Raw `HWND` for embedding plugin views.
    pub(crate) fn hwnd(&self) -> *mut c_void {
        self.shared.hwnd.get()
    }

    /// State handle usable from plugin callbacks on the same thread.
    pub(crate) fn shared(&self) -> Rc<EditorShared> {
        Rc::clone(&self.shared)
    }

    /// Show the window and bring it to the foreground.
    pub(crate) fn show(&self) {
        let hwnd = HWND(self.shared.hwnd.get());
        // SAFETY: live window.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }

    /// Restore if minimized and move to the front.
    pub(crate) fn bring_to_front(&self) {
        let hwnd = HWND(self.shared.hwnd.get());
        // SAFETY: live window.
        unsafe {
            let cmd = if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            };
            let _ = ShowWindow(hwnd, cmd);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        let hwnd = self.shared.hwnd.replace(std::ptr::null_mut());
        if hwnd.is_null() {
            return;
        }
        let hwnd = HWND(hwnd);
        // SAFETY: live window owned by this thread; the user data is cleared first
        // so the window procedure never sees a dangling pointer.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(hwnd);
        }
    }
}
