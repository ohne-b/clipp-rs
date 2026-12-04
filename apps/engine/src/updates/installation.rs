use super::manifest::{CURRENT, version};
use anyhow::{Context, Result, ensure};
pub use clipp_protocol::installation::{lock, lock_directories};
use semver::Version;
use std::{
    ffi::OsString,
    fs, io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::SYNCHRONIZE,
    System::{Diagnostics::ToolHelp::*, Threading::*},
};

#[derive(Debug, PartialEq, Eq)]
pub struct Installation {
    pub dir: PathBuf,
    pub version: Version,
}

pub fn registered() -> Result<Installation> {
    let value = clipp_protocol::installation::registered()?;
    Ok(Installation {
        dir: value.dir,
        version: version(&value.version)?,
    })
}

pub fn running() -> Result<Installation> {
    let install = registered()?;
    ensure!(
        install.version == version(CURRENT)?
            && std::env::current_exe()?.canonicalize()? == install.dir.join("clipp-engine.exe"),
        "Reopen clipp-rs from its registered installation"
    );
    Ok(install)
}

fn process(pid: u32) -> io::Result<OwnedHandle> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn image(handle: &OwnedHandle) -> Result<PathBuf> {
    let mut buffer = vec![0; 32768];
    let mut len = buffer.len() as u32;
    if unsafe {
        QueryFullProcessImageNameW(handle.as_raw_handle(), 0, buffer.as_mut_ptr(), &mut len)
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len as usize])).canonicalize()?)
}

fn processes(mut visit: impl FnMut(&PROCESSENTRY32W) -> Result<()>) -> Result<()> {
    let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error().into());
    }
    let snapshot = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) };
    while more != 0 {
        visit(&entry)?;
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) };
    }
    let error = io::Error::last_os_error();
    ensure!(
        error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32),
        "{error}"
    );
    Ok(())
}

pub fn parent_engine(install: &Installation) -> Result<OwnedHandle> {
    let mut pid = None;
    processes(|entry| {
        if entry.th32ProcessID == std::process::id() {
            pid = Some(entry.th32ParentProcessID);
        }
        Ok(())
    })?;
    let handle = process(pid.context("Cannot identify the recorder parent")?)?;
    ensure!(
        image(&handle)? == install.dir.join("clipp-engine.exe"),
        "Unexpected update parent"
    );
    Ok(handle)
}

pub fn wait_exit(handle: &OwnedHandle, millis: u32) -> Result<()> {
    ensure!(
        unsafe { WaitForSingleObject(handle.as_raw_handle(), millis) } == WAIT_OBJECT_0,
        "Timed out waiting for the installed application to close"
    );
    Ok(())
}

pub fn dashboards(dir: &Path) -> Result<Vec<OwnedHandle>> {
    let expected = dir.join("clipp-dashboard.exe");
    let mut matches = Vec::new();
    processes(|entry| {
        let end = entry
            .szExeFile
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(entry.szExeFile.len());
        if String::from_utf16_lossy(&entry.szExeFile[..end])
            .eq_ignore_ascii_case("clipp-dashboard.exe")
            && let Ok(handle) = process(entry.th32ProcessID)
            && image(&handle).is_ok_and(|path| path == expected)
        {
            matches.push(handle);
        }
        Ok(())
    })?;
    Ok(matches)
}

pub fn close_dashboards(dir: &Path) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn close(hwnd: HWND, pid: LPARAM) -> i32 {
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
            if owner == pid as u32
                && !GetPropW(hwnd, windows_sys::w!("ClippRS.Dashboard.app")).is_null()
            {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let open = dashboards(dir)?;
        if open.is_empty() {
            return Ok(());
        }
        ensure!(
            std::time::Instant::now() < deadline,
            "The installed dashboard did not close"
        );
        for handle in open {
            let pid = unsafe { GetProcessId(handle.as_raw_handle()) };
            if pid != 0 {
                unsafe {
                    EnumWindows(Some(close), pid as LPARAM);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub fn clean_staging(root: &Path) {
    let cache = root.join("updates");
    let Ok(_cache_guard) = lock(&cache, true) else {
        return;
    };
    let Ok(items) = fs::read_dir(&cache) else {
        return;
    };
    for item in items.flatten() {
        let dir = item.path();
        if item
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix("job-"))
            .is_none_or(|suffix| {
                suffix.len() != 6 || !suffix.bytes().all(|c| c.is_ascii_alphanumeric())
            })
        {
            continue;
        }
        let Ok(guard) = lock(&dir, true) else {
            continue;
        };
        // A live coordinator pins this image. Never recursively delete an unknown entry.
        if let Err(e) = fs::remove_file(dir.join("coordinator.exe"))
            && e.kind() != io::ErrorKind::NotFound
        {
            continue;
        }
        for file in ["setup.exe", "latest.json", "latest.json.minisig"] {
            let _ = fs::remove_file(dir.join(file));
        }
        drop(guard);
        let _ = fs::remove_dir(dir);
    }
}
