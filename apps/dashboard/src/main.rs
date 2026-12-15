#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

slint::include_modules!();

mod app;
mod diagnostics;
mod features;
mod platform;

fn main() -> anyhow::Result<()> {
    app::run()
}
