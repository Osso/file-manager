//! File Manager application entry point.

mod app_assets;
mod app_events;
mod app_startup;
mod preview;
#[cfg(test)]
mod render_tests;
mod shortcuts;
mod theme;
mod ui;
mod window_management;

fn main() {
    app_startup::run();
}
