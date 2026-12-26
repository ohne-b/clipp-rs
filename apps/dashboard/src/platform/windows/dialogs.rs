use super::{hwnd, wide};
use crate::Dashboard;
use anyhow::{Context, Result};
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{ERROR_CANCELLED, HWND},
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
    UI::{
        Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST,
            FOS_STRICTFILETYPES, FileSaveDialog, IFileDialog, IShellItem, SIGDN_FILESYSPATH,
        },
        WindowsAndMessaging::{
            IDNO, IDOK, IDYES, MB_DEFBUTTON2, MB_ICONINFORMATION, MB_ICONWARNING, MB_OKCANCEL,
            MB_YESNO, MB_YESNOCANCEL, MessageBoxW,
        },
    },
};
use windows::core::{PCWSTR, w};

pub fn game_executable(ui: &Dashboard) -> Result<Option<PathBuf>> {
    pick_path(ui, false)
}

pub fn pick_path(ui: &Dashboard, folder: bool) -> Result<Option<PathBuf>> {
    use windows::Win32::UI::Shell::{FOS_FILEMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog};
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
        choose_file(&dialog, hwnd(ui)?)?
            .as_ref()
            .map(shell_path)
            .transpose()
    }
}

fn choose_file(dialog: &IFileDialog, owner: HWND) -> Result<Option<IShellItem>> {
    unsafe {
        if let Err(error) = dialog.Show(Some(owner)) {
            if error.code() == ERROR_CANCELLED.to_hresult() {
                return Ok(None);
            }
            return Err(error.into());
        }
        Ok(Some(dialog.GetResult()?))
    }
}

fn shell_path(item: &IShellItem) -> Result<PathBuf> {
    unsafe {
        let selected = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(OsString::from_wide(selected.as_wide()));
        CoTaskMemFree(Some(selected.0.cast()));
        Ok(path)
    }
}

pub fn export_destination(
    ui: &Dashboard,
    export_name: &OsStr,
    screenshot: bool,
) -> Result<Option<PathBuf>> {
    let owner = hwnd(ui)?;
    let (title, label, pattern, extension) = if screenshot {
        (
            w!("Export screenshot"),
            w!("PNG image"),
            w!("*.png"),
            w!("png"),
        )
    } else {
        (w!("Export clip"), w!("MP4 video"), w!("*.mp4"), w!("mp4"))
    };
    let mut folder: Option<IShellItem> = None;
    let mut name = wide(export_name);
    loop {
        let dialog: IFileDialog = unsafe {
            let dialog: IFileDialog =
                CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            // Exports are new files. Windows' Replace prompt would promise an
            // overwrite that the engine deliberately refuses.
            dialog.SetOptions(
                FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST | FOS_STRICTFILETYPES,
            )?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: label,
                pszSpec: pattern,
            }])?;
            dialog.SetDefaultExtension(extension)?;
            dialog.SetTitle(title)?;
            if let Some(folder) = &folder {
                dialog.SetFolder(folder)?;
            }
            dialog.SetFileName(PCWSTR(name.as_ptr()))?;
            dialog
        };
        let Some(item) = choose_file(&dialog, owner)? else {
            return Ok(None);
        };
        let path = shell_path(&item)?;
        if !path.try_exists()? {
            return Ok(Some(path));
        }
        let copy = numbered_copy(&path)?;
        let filename = copy.file_name().context("Missing export filename")?;
        let prompt = wide(OsStr::new(&format!(
            "A file with that name already exists.\n\nSave a copy as \"{}\"?\n\nChoose No to enter a different name.",
            filename.to_string_lossy()
        )));
        match unsafe {
            MessageBoxW(
                Some(owner),
                PCWSTR(prompt.as_ptr()),
                title,
                MB_YESNOCANCEL | MB_ICONINFORMATION,
            )
        } {
            IDYES => return Ok(Some(copy)),
            IDNO => {
                folder = Some(unsafe { item.GetParent()? });
                name = wide(filename);
            }
            _ => return Ok(None),
        }
    }
}

fn numbered_copy(path: &Path) -> Result<PathBuf> {
    let stem = path.file_stem().context("Missing export filename")?;
    let extension = path.extension().context("Missing export extension")?;
    for n in 1..=9999 {
        let mut name = stem.to_owned();
        name.push(format!("-{n}."));
        name.push(extension);
        let candidate = path.with_file_name(name);
        if !candidate.try_exists()? {
            return Ok(candidate);
        }
    }
    anyhow::bail!("Choose a different name or folder for this export.")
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

pub fn confirm_trash(ui: &Dashboard, all: bool, count: usize) -> Result<bool> {
    let prompt = if all {
        "Permanently delete everything in Trash, including items on other pages and hidden by filters?".to_owned()
    } else if count == 1 {
        "Permanently delete the selected item?".to_owned()
    } else {
        format!("Permanently delete {count} selected items?")
    };
    let text = wide(OsStr::new(&format!("{prompt}\n\nThis cannot be undone.")));
    confirm(ui, w!("Delete permanently"), PCWSTR(text.as_ptr()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_the_first_available_copy_without_writing_anything() -> Result<()> {
        let folder = tempfile::tempdir()?;
        for extension in ["mp4", "PNG"] {
            let file = |suffix: &str| folder.path().join(format!("Café.1{suffix}.{extension}"));
            std::fs::write(file(""), b"original")?;
            std::fs::write(file("-1"), b"first copy")?;
            std::fs::write(file("-3"), b"third copy")?;
            let next = numbered_copy(&file(""))?;
            assert_eq!(next, file("-2"));
            assert!(!next.exists());
            assert_eq!(std::fs::read(file(""))?, b"original");
            assert_eq!(std::fs::read(file("-1"))?, b"first copy");
        }
        Ok(())
    }
}
