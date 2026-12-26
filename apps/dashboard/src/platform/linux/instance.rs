use crate::Dashboard;
use anyhow::{Context, Result, ensure};
use slint::{ComponentHandle, Timer, TimerMode, winit_030::WinitWindowAccessor};
use std::{
    fs::{self, File},
    io,
    os::unix::{fs::FileTypeExt, net::UnixDatagram},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) type InstanceMarker = PathBuf;

pub fn instance_marker() -> Result<InstanceMarker> {
    Ok(clipp_protocol::runtime_dir()?.join("dashboard.sock"))
}

fn lockfile(path: &Path) -> io::Result<File> {
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

pub fn wait_for_exit() -> Result<()> {
    let dir = clipp_protocol::runtime_dir()?;
    let deadline = Instant::now() + Duration::from_secs(30);
    for name in [
        format!("engine-v{}.lock", clipp_protocol::VERSION),
        "dashboard.lock".into(),
    ] {
        let file = lockfile(&dir.join(name))?;
        while let Err(error) = file.try_lock() {
            if let std::fs::TryLockError::Error(error) = error {
                return Err(error.into());
            }
            ensure!(
                Instant::now() < deadline,
                "Previous instance is still closing"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

pub fn acquire_instance(marker: &Path, clip: Option<&str>) -> Result<Option<File>> {
    let lock = lockfile(&marker.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => {
            if let Ok(meta) = marker.symlink_metadata() {
                ensure!(
                    meta.file_type().is_socket(),
                    "Unexpected dashboard socket entry"
                );
                fs::remove_file(marker)?;
            }
            Ok(Some(lock))
        }
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
        Err(std::fs::TryLockError::WouldBlock) => {
            let client = UnixDatagram::unbound()?;
            client.set_write_timeout(Some(Duration::from_secs(1)))?;
            let message = format!("open:{}", clip.unwrap_or_default());
            let deadline = Instant::now() + Duration::from_secs(5);
            while let Err(error) = client.send_to(message.as_bytes(), marker) {
                if Instant::now() >= deadline {
                    return Err(error).context("The existing dashboard did not respond");
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None)
        }
    }
}

pub(super) fn listen(ui: &Dashboard, marker: &Path) -> Result<Timer> {
    let server = UnixDatagram::bind(marker)?;
    server.set_nonblocking(true)?;
    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(125), move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut bytes = [0; 134];
        for _ in 0..8 {
            let Ok(size) = server.recv(&mut bytes) else {
                break;
            };
            if &bytes[..size] == b"quit" {
                let _ = ui.hide();
                break;
            }
            if let Ok(message) = std::str::from_utf8(&bytes[..size])
                && let Some(id) = message.strip_prefix("open:")
                && id.len() <= 128
            {
                ui.window().set_minimized(false);
                ui.window().with_winit_window(|w| w.focus_window());
                ui.invoke_reopen(id.into());
            }
        }
    });
    Ok(timer)
}
