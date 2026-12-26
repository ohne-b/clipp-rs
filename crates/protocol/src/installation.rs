use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    fs::File,
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::{
    Storage::FileSystem::*, System::WindowsProgramming::GetPrivateProfileStringW,
};
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\clipp-rs";
const STAMP: &str = ".clipp-rs-install.ini";

fn stamp_value(path: &Path, field: &str) -> Result<OsString> {
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let field: Vec<u16> = field.encode_utf16().chain([0]).collect();
    let mut buffer = [0; 1024];
    let len = unsafe {
        GetPrivateProfileStringW(
            windows_sys::w!("Install"),
            field.as_ptr(),
            std::ptr::null(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            path.as_ptr(),
        )
    } as usize;
    ensure!(
        len > 0 && len < buffer.len() - 1,
        "Invalid clipp-rs installation marker"
    );
    Ok(OsString::from_wide(&buffer[..len]))
}

#[derive(Debug, PartialEq, Eq)]
pub struct Installation {
    pub dir: PathBuf,
    pub version: String,
}

pub fn registered() -> Result<Installation> {
    ensure!(
        crate::scope()? == "app",
        "Updates require the installed production recorder"
    );
    // Both setup and the recorder are native x64. Explicitly select setup's registry view.
    let key = windows_registry::CURRENT_USER
        .options()
        .read()
        .access(0x0100)
        .open(KEY)
        .context("Install clipp-rs with Windows setup to use in-app updates")?;
    let dir = PathBuf::from(key.get_string("InstallLocation")?);
    ensure!(
        dir.is_absolute()
            && matches!(dir.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))),
        "InstallLocation must be on a local drive"
    );
    let _dirs = lock_directories(&dir)?;
    let stamp = dir.join(STAMP);
    let _stamp = lock(&stamp, false)?;
    let inventory = key.open("Files")?;
    ensure!(
        inventory.get_u32(STAMP)? == 1
            && inventory.get_u32("Uninstall.exe")? == 1
            && stamp_value(&stamp, "Product")? == "clipp-rs"
            && stamp_value(&stamp, "Path")? == dir.as_os_str(),
        "The installation marker does not match Windows setup"
    );
    let dir = dir.canonicalize()?;
    for name in ["clipp-engine.exe", "clipp-dashboard.exe", "Uninstall.exe"] {
        let file = dir.join(name);
        ensure!(
            file.is_file() && file.canonicalize()? == file,
            "Incomplete or redirected installation"
        );
    }
    Ok(Installation {
        dir,
        version: key.get_string("DisplayVersion")?,
    })
}

pub fn lock(path: &Path, directory: bool) -> Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(if directory {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else {
            FILE_SHARE_READ
        })
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT
                | if directory {
                    FILE_FLAG_BACKUP_SEMANTICS
                } else {
                    0
                },
        )
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && if directory {
                meta.is_dir()
            } else {
                meta.is_file()
            },
        "Invalid staging entry"
    );
    Ok(file)
}

// Pin each resolved path component against renaming while an image is opened by name.
pub fn lock_directories(dir: &Path) -> Result<Vec<File>> {
    dir.ancestors()
        .filter(|p| p.parent().is_some())
        .map(|p| lock(p, true))
        .collect()
}

pub fn installed_directory() -> Result<PathBuf> {
    let install = registered()?;
    ensure!(
        install.version == env!("CARGO_PKG_VERSION"),
        "Reopen the registered version of clipp-rs"
    );
    Ok(install.dir)
}

pub const UPDATE_LOCK: &str = "update.lock";

pub fn engine_command() -> Result<std::process::Command> {
    let path = std::env::current_exe()?.with_file_name("clipp-engine.exe");
    anyhow::ensure!(
        path.is_file(),
        "clipp-engine.exe is missing from this installation"
    );
    Ok(crate::media::media_command(&path))
}

pub fn installation_in_progress() -> bool {
    if crate::scope().as_deref().ok() != Some("app") {
        return false;
    }
    let Some(base) = std::env::var_os("LOCALAPPDATA") else {
        return false;
    };
    let Ok(file) = File::open(PathBuf::from(base).join("clipp-rs").join(UPDATE_LOCK)) else {
        return false;
    };
    matches!(
        file.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    )
}
