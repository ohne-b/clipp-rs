use anyhow::{Context, bail};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::{Child, Command},
    ptr,
};
use windows_sys::Win32::System::JobObjects::*;

pub fn media_dir() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let beside = exe.parent().unwrap().join("media");
    if beside.join("ffmpeg.exe").is_file() {
        return Ok(beside);
    }
    if let Some(target) = exe.parent().and_then(Path::parent)
        && target.file_name().is_some_and(|s| s == "target")
        && let Some(repo) = target.parent()
    {
        let dev = repo.join("tools/media");
        if dev.join("ffmpeg.exe").is_file() {
            return Ok(dev);
        }
    }
    bail!("Install the media tools in the media directory beside the executable")
}

pub fn media_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Closing the parent also closes its job handles and terminates its media workers.
pub fn supervise(child: &mut Child) -> anyhow::Result<OwnedHandle> {
    let result = (|| unsafe {
        let raw = CreateJobObjectW(ptr::null(), ptr::null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as _,
            size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    })();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result.context("Attaching media process to Windows job")
}
