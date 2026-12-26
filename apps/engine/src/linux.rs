//! Desktop services share one D-Bus event loop for the lifetime of the engine.
pub mod autostart;
mod desktop;
pub mod display;
pub mod replay;

pub(crate) use desktop::Desktop;
use std::sync::LazyLock;
use tokio::runtime::{Builder, Runtime};

pub fn portal_runtime() -> anyhow::Result<&'static Runtime> {
    static RUNTIME: LazyLock<std::io::Result<Runtime>> = LazyLock::new(|| {
        Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("desktop-portals")
            .enable_all()
            .build()
    });
    RUNTIME.as_ref().map_err(|e| anyhow::anyhow!("{e}"))
}

pub fn wayland() -> bool {
    Desktop::current() == Desktop::Wayland
}
