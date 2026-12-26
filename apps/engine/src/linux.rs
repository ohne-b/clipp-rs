//! Desktop services share one D-Bus event loop for the lifetime of the engine.
pub mod autostart;
pub mod display;
pub mod replay;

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
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|s| !s.is_empty()))
}
