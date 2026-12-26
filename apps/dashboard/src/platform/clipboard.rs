use arboard::Clipboard;
#[cfg(target_os = "linux")]
use arboard::SetExtLinux;
#[cfg(windows)]
use arboard::SetExtWindows;
use std::path::Path;

pub fn sequence() -> Option<u32> {
    #[cfg(windows)]
    {
        Some(unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() })
    }
    // A render can finish minutes after the request. Where there is no
    // change counter, offer the file for explicit copy once it is ready.
    #[cfg(target_os = "linux")]
    None
}

fn write(operation: impl FnOnce(&mut Clipboard) -> Result<(), arboard::Error>) -> bool {
    let Ok(mut clipboard) = Clipboard::new() else {
        return false;
    };
    if operation(&mut clipboard).is_err() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        // X11 requests selection contents from the owning client on paste.
        thread_local! {
            static OWNER: std::cell::RefCell<Option<Clipboard>> = const { std::cell::RefCell::new(None) };
        }
        OWNER.with(|owner| owner.replace(Some(clipboard)));
    }
    true
}

pub fn file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(target_os = "linux")]
    if wayland()
        && let Ok(uri) = gst::glib::filename_to_uri(path, None)
        && send("text/uri-list", &format!("{uri}\r\n"))
    {
        return true;
    }
    write(|clipboard| {
        let data = clipboard.set().exclude_from_history();
        #[cfg(windows)]
        let data = data.exclude_from_cloud();
        data.file_list(&[path])
    })
}

pub fn text(text: &str) -> bool {
    #[cfg(target_os = "linux")]
    if wayland() && send("text/plain;charset=utf-8", text) {
        return true;
    }
    write(|clipboard| {
        let data = clipboard.set().exclude_from_history();
        #[cfg(windows)]
        let data = data.exclude_from_cloud();
        data.text(text)
    })
}

#[cfg(target_os = "linux")]
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some()
}

#[cfg(target_os = "linux")]
fn send(mime: &str, data: &str) -> bool {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let Ok(mut child) = Command::new("wl-copy")
        .args(["--type", mime])
        .stdin(Stdio::piped())
        .spawn()
    else {
        return false;
    };
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(data.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && sent
}
