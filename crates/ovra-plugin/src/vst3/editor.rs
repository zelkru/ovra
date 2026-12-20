//! VST3 `IPlugView`: plugin editor windows.
//!
//! On Windows the view is attached to a host-owned top-level window as an
//! `HWND` child. On other platforms every call reports
//! [`PluginError::Unsupported`].

use super::Vst3Control;
use crate::error::{PluginError, Result};

#[cfg(windows)]
pub(super) use win::Vst3Editor;

#[cfg(not(windows))]
pub(super) enum Vst3Editor {}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::editor::{EditorShared, EditorWindow};
    use std::rc::Rc;
    use vst3::Steinberg::Vst::IEditControllerTrait;
    use vst3::Steinberg::{
        kInvalidArgument, kPlatformTypeHWND, kResultOk, tresult, IPlugFrame, IPlugFrameTrait,
        IPlugView, IPlugViewTrait, ViewRect,
    };
    use vst3::{Class, ComPtr, ComRef, ComWrapper};

    /// Host side of `IPlugFrame`: resizes our window when the plugin asks.
    struct PlugFrame {
        shared: Rc<EditorShared>,
    }

    impl Class for PlugFrame {
        type Interfaces = (IPlugFrame,);
    }

    impl IPlugFrameTrait for PlugFrame {
        unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
            if view.is_null() || new_size.is_null() {
                return kInvalidArgument;
            }
            // SAFETY: both pointers come from the plugin and are valid for this call.
            let (rect, view) = unsafe { (&mut *new_size, ComRef::from_raw(view)) };
            let (w, h) = (
                (rect.right - rect.left).max(1) as u32,
                (rect.bottom - rect.top).max(1) as u32,
            );
            self.shared.set_client_size(w, h);
            if let Some(view) = view {
                // SAFETY: the view is alive for the duration of its own callback.
                unsafe { view.onSize(new_size) };
            }
            kResultOk
        }
    }

    pub(crate) struct Vst3Editor {
        view: ComPtr<IPlugView>,
        // Kept alive for as long as the view may call it.
        _frame: ComWrapper<PlugFrame>,
        window: EditorWindow,
        shared: Rc<EditorShared>,
        resizable: bool,
    }

    impl Drop for Vst3Editor {
        fn drop(&mut self) {
            // SAFETY: detach in the order the spec requires; `view` is still live here.
            unsafe {
                self.view.removed();
                self.view.setFrame(std::ptr::null_mut());
            }
            // Fields drop next: the view is released before the window is destroyed.
        }
    }

    impl Vst3Control {
        /// Create a view and check that it can be shown in an `HWND`.
        fn create_view(&self) -> Option<ComPtr<IPlugView>> {
            let controller = self.inner.controller.as_ref()?;
            // SAFETY: plain COM calls on an initialized controller; a non-null result
            // is one owned reference.
            unsafe {
                let raw = controller.createView(c"editor".as_ptr());
                let view = ComPtr::from_raw(raw)?;
                (view.isPlatformTypeSupported(kPlatformTypeHWND) == kResultOk).then_some(view)
            }
        }

        pub(crate) fn has_editor_impl(&mut self) -> bool {
            self.editor.is_some() || self.create_view().is_some()
        }

        pub(crate) fn editor_is_open_impl(&self) -> bool {
            self.editor
                .as_ref()
                .is_some_and(|e| !e.shared.close_requested())
        }

        pub(crate) fn open_editor_impl(&mut self, title: &str) -> Result<()> {
            if self.editor.is_some() {
                self.idle_impl();
            }
            if let Some(editor) = &self.editor {
                editor.window.bring_to_front();
                return Ok(());
            }
            let view = self.create_view().ok_or_else(|| {
                PluginError::Unsupported("plugin has no editor for this platform".into())
            })?;
            let mut rect = ViewRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: valid out pointer; queries on a live view.
            let (ok, resizable) = unsafe {
                (
                    view.getSize(&mut rect) == kResultOk,
                    view.canResize() == kResultOk,
                )
            };
            let (w, h) = if ok {
                (
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                )
            } else {
                (640, 480)
            };
            let window = EditorWindow::create(title, w, h, resizable)?;
            let shared = window.shared();
            let frame = ComWrapper::new(PlugFrame {
                shared: Rc::clone(&shared),
            });
            let frame_ptr = frame
                .as_com_ref::<IPlugFrame>()
                .ok_or_else(|| PluginError::Plugin("frame interface".into()))?
                .as_ptr();
            // SAFETY: the frame outlives the view (see `Vst3Editor`) and the window
            // is a live HWND that outlives the attachment.
            let attached = unsafe {
                view.setFrame(frame_ptr);
                view.attached(window.hwnd(), kPlatformTypeHWND)
            };
            if attached != kResultOk {
                // SAFETY: undo `setFrame` on the failure path.
                unsafe { view.setFrame(std::ptr::null_mut()) };
                return Err(PluginError::Plugin(format!(
                    "editor attach failed (code {attached:#x})"
                )));
            }
            window.show();
            window.bring_to_front();
            self.editor = Some(Vst3Editor {
                view,
                _frame: frame,
                window,
                shared,
                resizable,
            });
            Ok(())
        }

        pub(crate) fn close_editor_impl(&mut self) {
            self.editor = None;
        }

        pub(crate) fn idle_impl(&mut self) {
            let Some(editor) = &self.editor else {
                return;
            };
            if editor.shared.close_requested() {
                self.editor = None;
                return;
            }
            if let (Some((w, h)), true) = (editor.shared.take_pending_size(), editor.resizable) {
                let mut rect = ViewRect {
                    left: 0,
                    top: 0,
                    right: w as i32,
                    bottom: h as i32,
                };
                // SAFETY: live view, valid rect pointer.
                unsafe {
                    editor.view.checkSizeConstraint(&mut rect);
                    editor.view.onSize(&mut rect);
                }
                let (cw, ch) = (
                    (rect.right - rect.left).max(1) as u32,
                    (rect.bottom - rect.top).max(1) as u32,
                );
                if (cw, ch) != (w, h) {
                    editor.shared.set_client_size(cw, ch);
                }
            }
        }
    }
}

#[cfg(not(windows))]
impl Vst3Control {
    pub(crate) fn has_editor_impl(&mut self) -> bool {
        false
    }
    pub(crate) fn editor_is_open_impl(&self) -> bool {
        false
    }
    pub(crate) fn open_editor_impl(&mut self, _title: &str) -> Result<()> {
        Err(PluginError::Unsupported(
            "plugin editors are not yet supported on this platform".into(),
        ))
    }
    pub(crate) fn close_editor_impl(&mut self) {}
    pub(crate) fn idle_impl(&mut self) {}
}
