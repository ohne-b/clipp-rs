pub(crate) mod client;
pub(crate) mod dialogs;
pub(crate) mod frame;
pub(crate) mod player;
mod shortcuts;

use crate::Dashboard;
use anyhow::{Result, bail};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
use windows::Win32::{
    Foundation::{FILETIME, HWND, SYSTEMTIME},
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    },
};

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

fn hwnd(ui: &Dashboard) -> Result<HWND> {
    match ui.window().window_handle().window_handle()?.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(HWND(handle.hwnd.get() as *mut _)),
        _ => bail!("clipp-rs requires a Windows window"),
    }
}

pub(crate) struct ComApartment;

impl ComApartment {
    pub fn init() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub(crate) fn date(created_ms: u64) -> String {
    let ticks = created_ms
        .saturating_mul(10_000)
        .saturating_add(116_444_736_000_000_000);
    let file_time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let converted = unsafe {
        FileTimeToSystemTime(&file_time, &mut utc)
            .and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut local))
    };
    if converted.is_err() {
        return String::new();
    }
    format!("{:04}-{:02}-{:02}", local.wYear, local.wMonth, local.wDay)
}
