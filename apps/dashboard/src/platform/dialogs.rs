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
            FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FileSaveDialog, IFileDialog,
            SIGDN_FILESYSPATH,
        },
        WindowsAndMessaging::{
            IDOK, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_OKCANCEL, MB_YESNO, MessageBoxW,
        },
    },
};
use windows::core::{PCWSTR, w};

pub fn game_executable(ui: &Dashboard) -> Result<Option<PathBuf>> {
    pick_path(ui, false)
}

pub fn pick_path(ui: &Dashboard, folder: bool) -> Result<Option<PathBuf>> {
    use windows::Win32::UI::Shell::{
        Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    };
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetTitle(if folder {
            w!("Choose a recording location")
        } else {
            w!("Choose an application executable")
        })?;
        dialog.SetOptions(
            FOS_FORCEFILESYSTEM
                | FOS_NOCHANGEDIR
                | FOS_PATHMUSTEXIST
                | if folder {
                    FOS_PICKFOLDERS
                } else {
                    FOS_FILEMUSTEXIST
                },
        )?;
        if !folder {
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("Applications"),
                pszSpec: w!("*.exe"),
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
        Ok(Some(path))
    }
}

pub fn export_destination(
    ui: &Dashboard,
    export_name: &OsStr,
    screenshot: bool,
) -> Result<Option<PathBuf>> {
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST)?;
        let name = wide(export_name);
        dialog.SetFileName(PCWSTR(name.as_ptr()))?;
        if screenshot {
            dialog.SetTitle(w!("Export screenshot"))?;
            dialog.SetDefaultExtension(w!("png"))?;
        } else {
            dialog.SetTitle(w!("Export clip"))?;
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
        anyhow::ensure!(!path.exists(), "Choose a new destination file");
        Ok(Some(path))
    }
}

pub fn confirm_delete(ui: &Dashboard, title: &str, screenshot: bool) -> Result<bool> {
    let subject = if screenshot { "screenshot" } else { "video" };
    let prompt = format!(
        "Permanently delete \"{title}\"?\n\nThe {subject} and its library entry will be removed. This action cannot be undone."
    );
    let wide = wide(OsStr::new(&prompt));
    let selected = unsafe {
        MessageBoxW(
            Some(hwnd(ui)?),
            PCWSTR(wide.as_ptr()),
            if screenshot {
                w!("Delete screenshot permanently")
            } else {
                w!("Delete clip permanently")
            },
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
