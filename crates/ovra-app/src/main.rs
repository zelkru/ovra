//! Ovra desktop application entry point.

mod actions;
mod app;
mod drawer;
mod header;
mod inserts;
mod meters;
mod mini;
mod panels;
mod voice;
mod simple;
mod params_panel;
mod settings;
mod toast;
mod widgets;

#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATOR: assert_no_alloc::AllocDisabler = assert_no_alloc::AllocDisabler;

fn main() -> eframe::Result {
    let settings = settings::Settings::load();
    let viewport = egui::ViewportBuilder::default()
        .with_title("Ovra")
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
