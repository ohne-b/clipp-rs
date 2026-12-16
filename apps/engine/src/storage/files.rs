use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) fn recording_name(filename: &str) -> Option<(&str, &str)> {
    let id = filename.strip_suffix(".mp4")?;
    if !valid_media_name(id, filename) {
        return None;
    }
    let (prefix, _) = id.split_once('-')?;
    match prefix {
        "Clip" => Some((id, "clip")),
        "Session" => Some((id, "session")),
        _ => None,
    }
}

pub(super) fn valid_media_name(id: &str, filename: &str) -> bool {
    let Some((prefix, token)) = id.split_once('-') else {
        return false;
    };
    let extension = match prefix {
        "Clip" | "Session" | "Import" | "Edit" => ".mp4",
        "Screenshot" => ".png",
        _ => return false,
    };
    filename.strip_suffix(extension) == Some(id)
        && token.len() <= 64
        && token.split('-').all(|segment| {
            !segment.is_empty() && segment.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

pub(super) fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{nanos:x}-{:x}-{:x}",
        std::process::id(),
        FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

pub(super) fn copy_new(source: &Path, target: &Path) -> io::Result<()> {
    let mut source = File::open(source)?;
    let mut target_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)?;
    let result = io::copy(&mut source, &mut target_file).and_then(|_| target_file.sync_all());
    if result.is_err() {
        drop(target_file);
        let _ = fs::remove_file(target);
    }
    result.map(|_| ())
}

pub(super) fn open_import_source(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

#[cfg(windows)]
pub(super) fn delete_managed(path: &Path) -> io::Result<()> {
    use std::{
        ffi::OsString,
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::*;
    let file = match File::options()
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
    {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    // Verify the exact entry on the handle that will perform deletion.
    let mut name = vec![0_u16; 32768];
    let n = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            0,
        )
    };
    if n == 0 {
        return Err(io::Error::last_os_error());
    }
    if n as usize >= name.len() || Path::new(&OsString::from_wide(&name[..n as usize])) != path {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "Media entry resolved outside the library",
        ));
    }
    let information = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&information as *const FILE_DISPOSITION_INFO).cast(),
            size_of_val(&information) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn delete_managed(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(windows)]
pub(crate) fn publish_new(source: &Path, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let source: Vec<u16> = source.as_os_str().encode_wide().chain([0]).collect();
    let target: Vec<u16> = target.as_os_str().encode_wide().chain([0]).collect();
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub(crate) fn publish_new(source: &Path, target: &Path) -> io::Result<()> {
    fs::hard_link(source, target)?;
    let _ = fs::remove_file(source);
    Ok(())
}
