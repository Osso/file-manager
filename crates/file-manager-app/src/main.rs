#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! File Manager application entry point.

mod app_assets;
mod app_events;
mod app_startup;
mod cli_args;
mod preview;
mod theme;
mod ui;
mod window_management;

fn main() {
    app_startup::run();
}
