#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

slint::include_modules!();

mod app;
mod diagnostics;
mod features;
mod platform;

fn main() -> anyhow::Result<()> {
    app::run()
}

#[cfg(test)]
fn test_dashboard() -> anyhow::Result<Dashboard> {
    let start = std::time::Instant::now();
    test_dashboard_with_clock(move || start.elapsed())
}

#[cfg(test)]
fn test_dashboard_with_clock(
    clock: impl Fn() -> std::time::Duration + 'static,
) -> anyhow::Result<Dashboard> {
    use slint::platform::{
        Platform, PlatformError, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    };
    use std::rc::Rc;
    struct Headless(
        Rc<MinimalSoftwareWindow>,
        Box<dyn Fn() -> std::time::Duration>,
    );
    impl Platform for Headless {
        fn duration_since_start(&self) -> std::time::Duration {
            (self.1)()
        }
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
    }
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window, Box::new(clock))))?;
    Ok(Dashboard::new()?)
}
