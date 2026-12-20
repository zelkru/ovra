//! Windows notification area. Keep the audio session alive when the window closes.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE};

pub struct Tray {
    _icon: TrayIcon,
    quitting: Arc<AtomicBool>,
}

impl Tray {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawWindowHandle::Win32(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = window.hwnd.get();
        let menu = Menu::new();
        let open = MenuItem::new("Open Ovra", true, None);
        let quit = MenuItem::new("Quit Ovra", true, None);
        menu.append_items(&[&open, &quit]).ok()?;
        let image = crate::icon();
        let icon = Icon::from_rgba(image.rgba, image.width, image.height).ok()?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Ovra")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        let ctx = cc.egui_ctx.clone();
        let restore = move || {
            // SAFETY: this is the root window on the tray's event loop.
            // Wake it directly since a hidden window may not receive redraws.
            unsafe {
                ShowWindow(hwnd as _, SW_RESTORE);
                SetForegroundWindow(hwnd as _);
            }
            ctx.request_repaint();
        };
        let clicked = restore.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                clicked();
            }
        }));
        let quitting = Arc::new(AtomicBool::new(false));
        let exit = quitting.clone();
        let open_id = open.id().clone();
        let quit_id = quit.id().clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            if event.id == quit_id {
                exit.store(true, Ordering::Release);
                restore();
            } else if event.id == open_id {
                restore();
            }
        }));
        Some(Self {
            _icon: icon,
            quitting,
        })
    }

    pub fn update(&self, ctx: &egui::Context) {
        handle_close(ctx, self.quitting.load(Ordering::Acquire));
    }
}

fn handle_close(ctx: &egui::Context, quitting: bool) {
    if quitting {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    } else if ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, RawInput, ViewportCommand, ViewportEvent, ViewportId};

    #[test]
    fn close_hides_but_explicit_quit_takes_priority_without_painting() {
        let ctx = Context::default();
        let mut input = RawInput::default();
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
        let hide = ctx.run_logic(&input, |ctx| super::handle_close(ctx, false));
        let commands = &hide.viewport_commands[&ViewportId::ROOT];
        assert!(commands.contains(&ViewportCommand::CancelClose));
        assert!(commands.contains(&ViewportCommand::Visible(false)));
        let quit = ctx.run_logic(&input, |ctx| super::handle_close(ctx, true));
        let commands = &quit.viewport_commands[&ViewportId::ROOT];
        assert!(commands.contains(&ViewportCommand::Close));
        assert!(!commands.contains(&ViewportCommand::CancelClose));
    }
}
