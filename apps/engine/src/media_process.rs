use anyhow::{Context, bail};
use std::{
    io::{self, Read},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::JobObjects::*;

pub(crate) fn media_dir() -> anyhow::Result<PathBuf> {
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
    bail!("Install the media tools in the media directory beside the engine")
}

pub(crate) fn media_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Closing the engine also closes its job handles and terminates its media workers.
pub(crate) fn supervise(child: &mut Child) -> anyhow::Result<OwnedHandle> {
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

pub(crate) fn invoke(
    command: &mut Command,
    name: &str,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{name}: {error}"))?;
    #[cfg(windows)]
    let guard = supervise(&mut child).map_err(|error| error.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    thread::scope(|scope| {
        const STDOUT_LIMIT: usize = 32 * 1024;
        let stdout = scope.spawn(move || read_limited(stdout, STDOUT_LIMIT));
        let stderr = scope.spawn(move || read_limited(stderr, 4096));
        let deadline = Instant::now() + timeout;
        let status = (|| loop {
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                return Ok(status);
            }
            if Instant::now() >= deadline {
                return Err(format!("{name} exceeded its time limit"));
            }
            thread::sleep(Duration::from_millis(20));
        })();
        if status.is_err() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(windows)]
        drop(guard);
        let status = status?;
        let stdout = stdout.join().unwrap().map_err(|error| error.to_string())?;
        let stderr = stderr.join().unwrap().map_err(|error| error.to_string())?;
        if stdout.len() > STDOUT_LIMIT {
            return Err(format!("{name} exceeded its output limit"));
        }
        if status.success() {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&stderr);
        let reason = stderr.trim().chars().take(500).collect::<String>();
        Err(format!("{name} exited with {status}. {reason}"))
    })
}

fn read_limited(stream: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    stream.take((limit + 1) as u64).read_to_end(&mut result)?;
    Ok(result)
}
