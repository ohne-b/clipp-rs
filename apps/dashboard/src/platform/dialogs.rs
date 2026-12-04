use super::{hwnd, wide};
use crate::Dashboard;
use anyhow::Result;
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStringExt,
    path::PathBuf,
};
use windows::Win32::{
    Foundation::ERROR_CANCELLED,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
    UI::{
        Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
            FOS_PATHMUSTEXIST, FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH,
        },
        WindowsAndMessaging::{
            IDOK, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MB_YESNO, MessageBoxW,
        },
    },
};
use windows::core::{PCWSTR, w};

pub fn choose_video(ui: &Dashboard, export_name: Option<&OsStr>) -> Result<Option<PathBuf>> {
    let dialog_class = if export_name.is_some() {
        FileSaveDialog
    } else {
        FileOpenDialog
    };
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(&dialog_class, None, CLSCTX_INPROC_SERVER)?;
        let options = FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
        if let Some(name) = export_name {
            dialog.SetOptions(options)?;
            let name = wide(name);
            dialog.SetFileName(PCWSTR(name.as_ptr()))?;
            dialog.SetTitle(w!("Export clip"))?;
        } else {
            dialog.SetOptions(options | FOS_FILEMUSTEXIST)?;
            dialog.SetTitle(w!("Import video"))?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("Video files"),
                pszSpec: w!("*.mp4;*.mov;*.mkv;*.webm;*.avi;*.m4v"),
            }])?;
        }
        if let Err(error) = dialog.Show(Some(hwnd(ui)?)) {
            if error.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(error.into());
        }
        let selected = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(selected.as_wide()));
        CoTaskMemFree(Some(selected.0.cast()));
        anyhow::ensure!(
            export_name.is_none() || !path.exists(),
            "Choose a new destination file"
        );
        Ok(Some(path))
    }
}

pub fn confirm_delete(ui: &Dashboard, title: &str) -> Result<bool> {
    let prompt = format!(
        "Permanently delete \"{title}\"?\n\nThe video and its library entry will be removed. This action cannot be undone."
    );
    let wide = wide(OsStr::new(&prompt));
    let selected = unsafe {
        MessageBoxW(
            Some(hwnd(ui)?),
            PCWSTR(wide.as_ptr()),
            w!("Delete clip permanently"),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    Ok(selected == IDYES)
}

pub fn confirm_update(ui: &Dashboard) -> Result<bool> {
    confirm(
        ui,
        w!("Install update and restart"),
        w!(
            "clipp-rs will finish any recordings in progress, install the update and restart. Continue?"
        ),
    )
}

pub fn confirm_uninstall(ui: &Dashboard) -> Result<bool> {
    confirm(
        ui,
        w!("Open clipp-rs uninstaller"),
        w!(
            "Before continuing in the uninstaller, choose Quit clipp-rs from the system tray and wait for any active recordings to finish. Open the uninstaller now?"
        ),
    )
}

fn confirm(ui: &Dashboard, title: PCWSTR, text: PCWSTR) -> Result<bool> {
    let selected = unsafe {
        MessageBoxW(
            Some(hwnd(ui)?),
            text,
            title,
            MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    Ok(selected == IDOK)
}
