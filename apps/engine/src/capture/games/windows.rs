use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
    },
    Storage::FileSystem::GetDriveTypeW,
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW,
    },
};

// Use the very same native handle as WGC, including after monitor enumeration changes.
pub(crate) fn executable(selector: &str) -> Option<PathBuf> {
    let (kind, id) = selector.split_once('=')?;
    let id: usize = id.parse().ok()?;
    let window = match kind {
        "hwnd" => id as HWND,
        "hmonitor" => display_window(id)?,
        _ => return None,
    };
    window_executable(window)
}

pub(super) fn window_executable(window: HWND) -> Option<PathBuf> {
    window_identity(window).map(|(path, _)| path)
}

pub(super) fn window_identity(window: HWND) -> Option<(PathBuf, u32)> {
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let result = process_path(process);
        CloseHandle(process);
        result.map(|path| (path, pid))
    }
}

pub(in crate::capture) fn process_path(
    process: windows_sys::Win32::Foundation::HANDLE,
) -> Option<PathBuf> {
    let mut buf = vec![0; 32768];
    let mut size = buf.len() as u32;
    (unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut size) } != 0)
        .then(|| OsString::from_wide(&buf[..size as usize]).into())
}

pub(super) fn display_window(monitor: usize) -> Option<HWND> {
    fn on_monitor(hwnd: HWND, monitor: usize) -> bool {
        unsafe {
            !hwnd.is_null()
                && IsIconic(hwnd) == 0
                && IsWindowVisible(hwnd) != 0
                && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) as usize == monitor
        }
    }
    unsafe extern "system" fn top_window(hwnd: HWND, data: isize) -> i32 {
        let (monitor, found) = unsafe { &mut *(data as *mut (usize, HWND)) };
        if !on_monitor(hwnd, *monitor) {
            return 1;
        }
        unsafe {
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                4,
            );
            if cloaked != 0 || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
                return 1;
            }
        }
        *found = hwnd;
        0
    }
    let active = unsafe { GetForegroundWindow() };
    if on_monitor(active, monitor) {
        return Some(active);
    }
    // The foreground window may be on another display. Use the top visible application on this one.
    let mut result = (monitor, std::ptr::null_mut() as HWND);
    unsafe {
        EnumWindows(
            Some(top_window),
            (&mut result as *mut (usize, HWND)) as isize,
        );
    }
    (!result.1.is_null()).then_some(result.1)
}

pub(super) fn local_drive(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    path.is_absolute() && matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6)
}
