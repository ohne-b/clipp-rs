#[cfg(windows)]
mod windows;
use std::{path::Path, process::Command};
#[cfg(windows)]
pub use windows::{media_dir, supervise};

pub fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
#[cfg(target_os = "linux")]
pub fn media_dir() -> anyhow::Result<std::path::PathBuf> {
    let paths = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&paths)
        .find(|p| p.is_absolute() && p.join("ffmpeg").is_file() && p.join("ffprobe").is_file())
        .ok_or_else(|| anyhow::anyhow!("Install FFmpeg and ffprobe to use the recorder"))
}

pub fn media_command(program: &Path) -> Command {
    let command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
        let mut command = command;
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
    #[cfg(not(windows))]
    command
}

use std::{
    io::{self, Read},
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

pub fn run_media(
    command: &mut Command,
    name: &str,
    timeout: Duration,
    completed: impl Fn() -> bool,
    read_output: impl FnOnce(std::process::ChildStdout) -> io::Result<Vec<u8>> + Send,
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
        let stdout = scope.spawn(move || read_output(stdout));
        let stderr = scope.spawn(move || read_limited(stderr, 4096));
        let deadline = Instant::now() + timeout;
        let status = (|| loop {
            if completed() {
                return Ok(None);
            }
            if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Err(format!("{name} exceeded its time limit"));
            }
            thread::sleep(Duration::from_millis(20));
        })();
        if !matches!(status, Ok(Some(_))) {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(windows)]
        drop(guard);
        let status = status?;
        let stdout = stdout.join().unwrap().map_err(|error| error.to_string())?;
        let stderr = stderr.join().unwrap().map_err(|error| error.to_string())?;
        if status.is_none_or(|status| status.success()) {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&stderr);
        let reason = stderr.trim().chars().take(500).collect::<String>();
        Err(format!("{name} exited with {}. {reason}", status.unwrap()))
    })
}

pub fn read_limited(stream: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    stream.take((limit + 1) as u64).read_to_end(&mut result)?;
    if result.len() > limit {
        return Err(io::Error::other("Media tool exceeded its output limit"));
    }
    Ok(result)
}

pub fn file_input<'a>(command: &'a mut Command, path: &Path, formats: &str) -> &'a mut Command {
    command
        .args([
            "-max_alloc",
            "268435456",
            "-max_pixels",
            "67108864",
            "-max_streams",
            "32",
            "-probesize",
            "20000000",
            "-analyzeduration",
            "5000000",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            formats,
            "-i",
        ])
        .arg(path)
}
