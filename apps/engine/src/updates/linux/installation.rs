use anyhow::{Context, Result, ensure};
use clipp_protocol::installation::Package;
use rustix::fs::OFlags;
use std::{
    fs::{self, File},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub struct Installation {
    pub dir: PathBuf,
    pub package: Package,
}

pub fn running() -> Result<Installation> {
    static INITIAL: OnceLock<(u64, u64)> = OnceLock::new();
    ensure!(
        clipp_protocol::scope()? == "app",
        "Updates are disabled in test scopes"
    );
    let package = Package::running()?;
    let dir = package.location();
    let meta = dir.symlink_metadata()?;
    let identity = (meta.dev(), meta.ino());
    ensure!(
        *INITIAL.get_or_init(|| identity) == identity,
        "Installation changed. Restart clipp-rs before updating"
    );
    if matches!(package, Package::AppImage(_)) {
        ensure!(
            meta.uid() == rustix::process::geteuid().as_raw(),
            "Updates require an AppImage owned by your account"
        );
    }
    Ok(Installation { dir, package })
}

pub fn lock(path: &Path, directory: bool) -> Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_dir() && directory || meta.is_file() && !directory,
        "Unexpected update cache entry"
    );
    file.try_lock().context("Update already in progress")?;
    Ok(file)
}

pub fn clean_staging(root: &Path) {
    let cache = root.join("updates");
    let Ok(_lock) = lock(&cache, true) else {
        return;
    };
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(suffix) = name.to_str().and_then(|n| n.strip_prefix("job-")) else {
            continue;
        };
        if suffix.len() == 6
            && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && let Ok(_guard) = lock(&entry.path().join("package"), false)
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
