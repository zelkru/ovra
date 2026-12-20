//! Ovra desktop application entry point.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod app;
mod drawer;
mod header;
mod inserts;
mod meters;
mod mini;
mod monitor;
mod panels;
mod params_panel;
mod settings;
mod simple;
mod toast;
#[cfg(windows)]
mod tray;
mod voice;
mod widgets;

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../icon.png")).expect("embedded Ovra icon")
}

fn main() -> eframe::Result {
    let settings = settings::Settings::load();
    let viewport = egui::ViewportBuilder::default()
        .with_title("Ovra")
        .with_icon(icon())
        .with_inner_size([settings.width, settings.height])
        .with_min_inner_size([app::MIN_WIDTH, app::MIN_HEIGHT])
        .with_decorations(true);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "Ovra",
        options,
        Box::new(move |cc| Ok(Box::new(app::OvraApp::new(cc, settings)))),
    )
}
