pub(crate) use clipp_protocol::media::{media_command, media_dir, supervise};
use std::{
    io::{self, Read},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(crate) fn invoke(
    command: &mut Command,
    name: &str,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    invoke_until(command, name, timeout, || false)
}

pub(crate) fn mp4_metadata(command: &mut Command, game: Option<&str>) {
    let flags = if let Some(game) = game {
        command.args(["-metadata", &format!("clipp_game={game}")]);
        "+faststart+use_metadata_tags"
    } else {
        "+faststart"
    };
    command.args(["-movflags", flags]);
}

pub(crate) fn invoke_until(
    command: &mut Command,
    name: &str,
    timeout: Duration,
    completed: impl Fn() -> bool,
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
        if stdout.len() > STDOUT_LIMIT {
            return Err(format!("{name} exceeded its output limit"));
        }
        if status.is_none_or(|status| status.success()) {
            return Ok(stdout);
        }
        let stderr = String::from_utf8_lossy(&stderr);
        let reason = stderr.trim().chars().take(500).collect::<String>();
        Err(format!("{name} exited with {}. {reason}", status.unwrap()))
    })
}

fn read_limited(stream: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    stream.take((limit + 1) as u64).read_to_end(&mut result)?;
    Ok(result)
}
