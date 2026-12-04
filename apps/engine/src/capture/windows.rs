use anyhow::{Context, Result, ensure};
use clipp_protocol::Choice;
use std::{mem::size_of, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
    Storage::FileSystem::GetDiskFreeSpaceExW,
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, IsWindow, IsWindowVisible, MONITORINFOF_PRIMARY,
    },
};

struct Monitor {
    handle: usize,
    rect: RECT,
    primary: bool,
}

unsafe extern "system" fn monitor_cb(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(handle, &mut info) } != 0 {
        unsafe { &mut *(data as *mut Vec<Monitor>) }.push(Monitor {
            handle: handle as usize,
            rect: info.rcMonitor,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    1
}

fn monitors() -> Vec<Monitor> {
    let mut items: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(monitor_cb),
            &mut items as *mut _ as isize,
        );
    }
    items.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    items
}

unsafe extern "system" fn window_cb(window: HWND, data: LPARAM) -> i32 {
    if unsafe { IsWindowVisible(window) } != 0 {
        let mut title = [0; 512];
        let n = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
        if n > 0 {
            unsafe { &mut *(data as *mut Vec<Choice>) }.push(Choice {
                id: format!("window:{}", window as usize),
                label: String::from_utf16_lossy(&title[..n as usize]),
            });
        }
    }
    1
}

pub(super) fn targets() -> Vec<Choice> {
    let mut result: Vec<_> = monitors()
        .iter()
        .enumerate()
        .map(|(i, m)| Choice {
            id: format!("display:{i}"),
            label: format!(
                "Display {} · {} × {}",
                i + 1,
                m.rect.right - m.rect.left,
                m.rect.bottom - m.rect.top
            ),
        })
        .collect();
    let mut windows: Vec<Choice> = Vec::new();
    unsafe {
        EnumWindows(Some(window_cb), &mut windows as *mut _ as isize);
    }
    windows.sort_by_key(|w| w.label.to_lowercase());
    result.extend(windows);
    result
}

pub(super) fn window_exists(hwnd: usize) -> bool {
    unsafe { IsWindow(hwnd as HWND) != 0 }
}
pub(super) fn selector(target: &str) -> Result<String> {
    let (kind, value) = target.split_once(':').context("Invalid target")?;
    let id: usize = value.parse()?;
    if kind == "window" {
        ensure!(window_exists(id), "The selected window has closed");
        return Ok(format!("hwnd={id}"));
    }
    ensure!(kind == "display", "Unknown target");
    let handle = monitors()
        .get(id)
        .context("The selected display is disconnected")?
        .handle;
    Ok(format!("hmonitor={handle}"))
}

pub(crate) fn available_space(dir: &Path) -> Result<u64> {
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut bytes, ptr::null_mut(), ptr::null_mut()) }
        == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(bytes)
}
