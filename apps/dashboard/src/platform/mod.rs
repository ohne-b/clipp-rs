mod backdrop;
pub(crate) mod client;
pub(crate) mod dialogs;
pub(crate) mod filmstrip;
pub(crate) mod frame;
pub(crate) mod player;
pub(crate) mod preview;
mod shortcuts;

use crate::Dashboard;
use anyhow::{Result, bail};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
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
