use crate::Dashboard;
use anyhow::{Result, ensure};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use slint::{ComponentHandle, winit_030::WinitWindowAccessor};
use std::{ffi::OsStr, path::PathBuf};

fn dialog(ui: &Dashboard) -> FileDialog {
    ui.window()
        .with_winit_window(|w| FileDialog::new().set_parent(w))
        .unwrap_or_default()
}

pub fn game_executable(ui: &Dashboard) -> Result<Option<PathBuf>> {
    pick_path(ui, false)
}

pub fn pick_path(ui: &Dashboard, folder: bool) -> Result<Option<PathBuf>> {
    Ok(if folder {
        dialog(ui)
            .set_title("Choose a recording location")
            .pick_folder()
    } else {
        dialog(ui)
            .set_title("Choose an application executable")
            .pick_file()
    })
}

pub fn export_destination(
    ui: &Dashboard,
    export_name: &OsStr,
    screenshot: bool,
) -> Result<Option<PathBuf>> {
    let (label, ext) = if screenshot {
        ("PNG image", "png")
    } else {
        ("MP4 video", "mp4")
    };
    let Some(mut path) = dialog(ui)
        .add_filter(label, &[ext])
        .set_file_name(export_name.to_string_lossy())
        .save_file()
    else {
        return Ok(None);
    };
    if path.extension().is_none() {
        path.set_extension(ext);
    }
    ensure!(!path.try_exists()?, "Choose a new file name for the export");
    Ok(Some(path))
}

fn confirm(ui: &Dashboard, title: &str, description: &str) -> bool {
    ui.window()
        .with_winit_window(|window| MessageDialog::new().set_parent(window))
        .unwrap_or_default()
        .set_level(MessageLevel::Warning)
        .set_buttons(MessageButtons::YesNo)
        .set_title(title)
        .set_description(description)
        .show()
        == MessageDialogResult::Yes
}

pub fn confirm_delete(ui: &Dashboard, title: &str, screenshot: bool) -> Result<bool> {
    let kind = if screenshot { "screenshot" } else { "video" };
    Ok(confirm(
        ui,
        "Delete permanently",
        &format!(
            "Permanently delete the {kind} “{title}” and its library entry? This cannot be undone."
        ),
    ))
}

pub fn confirm_trash(ui: &Dashboard, all: bool, count: usize) -> Result<bool> {
    let subject = if all {
        "all items in Trash, including items hidden by filters".into()
    } else {
        format!("{count} selected item(s)")
    };
    Ok(confirm(
        ui,
        "Delete permanently",
        &format!("Permanently delete {subject}? This cannot be undone."),
    ))
}

pub fn confirm_update(ui: &Dashboard) -> Result<bool> {
    let action = match clipp_protocol::installation::Package::running()? {
        clipp_protocol::installation::Package::Debian => {
            "quit and open the system package installer"
        }
        _ => "replace the AppImage and restart",
    };
    Ok(confirm(
        ui,
        "Install update",
        &format!("clipp-rs will finish any active recordings, then {action}. Continue?"),
    ))
}
