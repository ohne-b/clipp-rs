mod backdrop;
pub(crate) mod dialogs;
pub(crate) mod frame;
pub(crate) mod microphone;
pub(crate) mod player;
pub(crate) mod preview;
mod shortcuts;

use crate::Dashboard;
use anyhow::{Result, bail};
use clipp_protocol::VideoFormat;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;
use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
use windows::Win32::{
    Foundation::HWND,
    System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
};

pub(crate) const ENCODERS: [&str; 5] = ["auto", "software", "nvenc", "qsv", "amf"];
pub(crate) const FORMATS: [VideoFormat; 5] = [
    VideoFormat::H264,
    VideoFormat::Hevc,
    VideoFormat::Av1,
    VideoFormat::HevcHdr,
    VideoFormat::Av1Hdr,
];

pub(crate) fn configure(ui: &Dashboard) {
    let store = ui.global::<crate::Store>();
    store.set_has_push_to_talk(true);
    store.set_has_uninstaller(true);
    store.set_decoder_name("Windows".into());
    store.set_manual_update_help(
        "This portable copy updates manually. Download the next portable ZIP from Release notes."
            .into(),
    );
}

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
