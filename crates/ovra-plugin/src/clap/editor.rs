//! CLAP `gui` extension: plugin editor windows.
//!
//! On Windows the editor is embedded (`win32`) in a host-owned top-level
//! window. When a plugin only offers a floating window, that mode is used and
//! the plugin manages its own window. On other platforms every call reports
//! [`PluginError::Unsupported`].

use super::ClapControl;
use crate::error::{PluginError, Result};

#[cfg(windows)]
pub(super) use win::ClapEditor;

#[cfg(not(windows))]
pub(super) enum ClapEditor {}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::editor::{EditorShared, EditorWindow};
    use clack_extensions::gui::{GuiApiType, GuiConfiguration, GuiSize, Window};
    use std::ffi::CString;
    use std::rc::Rc;
    use std::sync::atomic::Ordering;

    pub(crate) enum ClapEditor {
        /// Plugin view embedded in our window.
        Embedded {
            window: EditorWindow,
            shared: Rc<EditorShared>,
            resizable: bool,
        },
        /// Plugin-managed window.
        Floating,
    }

    const EMBEDDED: GuiConfiguration<'static> = GuiConfiguration {
        api_type: GuiApiType::WIN32,
        is_floating: false,
    };
    const FLOATING: GuiConfiguration<'static> = GuiConfiguration {
        api_type: GuiApiType::WIN32,
        is_floating: true,
    };

    impl ClapControl {
        pub(crate) fn has_editor_impl(&mut self) -> bool {
            let Some(gui) = self.gui_ext else {
                return false;
            };
            let handle = self.instance.plugin_handle();
            gui.is_api_supported(&handle, EMBEDDED) || gui.is_api_supported(&handle, FLOATING)
        }

        pub(crate) fn editor_is_open_impl(&self) -> bool {
            match &self.editor {
                None => false,
                Some(ClapEditor::Embedded { shared, .. }) => {
                    !shared.close_requested() && !self.gui_closed()
                }
                Some(ClapEditor::Floating) => !self.gui_closed(),
            }
        }

        fn gui_closed(&self) -> bool {
            self.instance
                .access_shared_handler(|s| s.gui_closed.load(Ordering::Acquire))
        }

        pub(crate) fn open_editor_impl(&mut self, title: &str) -> Result<()> {
            if self.editor.is_some() {
                self.idle_impl();
            }
            if let Some(editor) = &self.editor {
                if let ClapEditor::Embedded { window, .. } = editor {
                    window.bring_to_front();
                } else if let Some(gui) = self.gui_ext {
                    let _ = gui.show(&self.instance.plugin_handle());
                }
                return Ok(());
            }
            let gui = self
                .gui_ext
                .ok_or_else(|| PluginError::Unsupported("plugin has no editor".into()))?;
            self.instance.access_shared_handler(|s| {
                s.gui_closed.store(false, Ordering::Release);
                s.gui_resize.store(0, Ordering::Release);
            });

            let embedded = gui.is_api_supported(&self.instance.plugin_handle(), EMBEDDED);
            if !embedded && !gui.is_api_supported(&self.instance.plugin_handle(), FLOATING) {
                return Err(PluginError::Unsupported(
                    "plugin editor has no win32 window mode".into(),
                ));
            }
            let config = if embedded { EMBEDDED } else { FLOATING };
            gui.create(&self.instance.plugin_handle(), config)
                .map_err(|e| PluginError::Plugin(e.to_string()))?;

            let editor = if embedded {
                match self.attach_embedded(gui, title) {
                    Ok(e) => e,
                    Err(e) => {
                        gui.destroy(&self.instance.plugin_handle());
                        return Err(e);
                    }
                }
            } else {
                if let Ok(t) = CString::new(title) {
                    gui.suggest_title(&self.instance.plugin_handle(), &t);
                }
                if gui.show(&self.instance.plugin_handle()).is_err() {
                    gui.destroy(&self.instance.plugin_handle());
                    return Err(PluginError::Plugin("plugin editor failed to show".into()));
                }
                ClapEditor::Floating
            };
            self.editor = Some(editor);
            Ok(())
        }

        fn attach_embedded(
            &mut self,
            gui: clack_extensions::gui::PluginGui,
            title: &str,
        ) -> Result<ClapEditor> {
            let resizable = gui.can_resize(&self.instance.plugin_handle());
            let size = gui
                .get_size(&self.instance.plugin_handle())
                .unwrap_or(GuiSize {
                    width: 640,
                    height: 480,
                });
            let window = EditorWindow::create(title, size.width, size.height, resizable)?;
            let shared = window.shared();
            // SAFETY: the window outlives the plugin GUI: it is dropped after `destroy`.
            let parent = unsafe { Window::from_win32_hwnd(window.hwnd()) };
            // SAFETY: see above; the handle is a live window.
            unsafe { gui.set_parent(&self.instance.plugin_handle(), parent) }
                .map_err(|e| PluginError::Plugin(e.to_string()))?;
            gui.show(&self.instance.plugin_handle())
                .map_err(|e| PluginError::Plugin(e.to_string()))?;
            window.show();
            window.bring_to_front();
            Ok(ClapEditor::Embedded {
                window,
                shared,
                resizable,
            })
        }

        pub(crate) fn close_editor_impl(&mut self) {
            let Some(editor) = self.editor.take() else {
                return;
            };
            if let Some(gui) = self.gui_ext {
                let handle = self.instance.plugin_handle();
                let _ = gui.hide(&handle);
                gui.destroy(&handle);
            }
            // The window goes last: the plugin view is a child of it.
            drop(editor);
        }

        pub(crate) fn idle_impl(&mut self) {
            let Some(editor) = &self.editor else {
                return;
            };
            let host_resize = self
                .instance
                .access_shared_handler(|s| s.gui_resize.swap(0, Ordering::AcqRel));
            let mut close = self.gui_closed();
            if let ClapEditor::Embedded {
                window,
                shared,
                resizable,
            } = editor
            {
                close |= shared.close_requested();
                if host_resize != 0 {
                    shared.set_client_size((host_resize >> 32) as u32, host_resize as u32);
                }
                if let (Some((w, h)), true, Some(gui)) =
                    (shared.take_pending_size(), *resizable, self.gui_ext)
                {
                    let handle = self.instance.plugin_handle();
                    let wanted = GuiSize {
                        width: w,
                        height: h,
                    };
                    let size = gui.adjust_size(&handle, wanted).unwrap_or(wanted);
                    if gui.set_size(&handle, size).is_ok() && size != wanted {
                        shared.set_client_size(size.width, size.height);
                    }
                }
                let _ = window;
            }
            if close {
                self.close_editor_impl();
            }
        }
    }
}

#[cfg(not(windows))]
impl ClapControl {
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
