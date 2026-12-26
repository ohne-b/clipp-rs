use anyhow::{Context, Result, ensure};
use clipp_protocol::Status;
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

// Linux may need a screen sharing grant, a first frame and encoder startup
// before the recorder opens its command socket. Allow the same time as Configure.
#[cfg(target_os = "linux")]
const STARTUP_TIMEOUT: Duration = Duration::from_secs(60);
#[cfg(windows)]
const STARTUP_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn connect(closing: &Receiver<()>) -> Result<Status> {
    if let Ok(status) = super::status() {
        return Ok(status);
    }
    ensure!(
        !clipp_protocol::installation_in_progress(),
        "clipp-rs is installing an update"
    );
    let mut child = clipp_protocol::installation::engine_command()?
        .arg("--background")
        .spawn()
        .context("Start the recorder")?;
    wait_for_recorder(closing, STARTUP_TIMEOUT, || {
        if let Ok(status) = super::status() {
            return Ok(Some(status));
        }
        // A successful exit can mean an earlier launch owns the library.
        if let Some(exit) = child.try_wait()? {
            ensure!(
                exit.success(),
                "The recorder stopped during startup ({exit})"
            );
        }
        Ok(None)
    })
}

fn wait_for_recorder<T>(
    closing: &Receiver<()>,
    timeout: Duration,
    mut poll: impl FnMut() -> Result<Option<T>>,
) -> Result<T> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(ready) = poll()? {
            return Ok(ready);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        ensure!(!remaining.is_zero(), "The recorder did not become ready");
        let delay = remaining.min(Duration::from_millis(150));
        if closing.recv_timeout(delay) != Err(RecvTimeoutError::Timeout) {
            anyhow::bail!("Dashboard closed during recorder startup");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn pending_launch_retries_status_until_ready() -> Result<()> {
        let (_open, closing) = mpsc::channel();
        let mut replies = [None, Some(42)].into_iter();
        let pid = wait_for_recorder(&closing, STARTUP_TIMEOUT, || Ok(replies.next().unwrap()))?;
        assert_eq!(pid, 42);
        Ok(())
    }

    #[test]
    fn close_timeout_and_failed_launch_end_the_wait() {
        let (open, closing) = mpsc::channel();
        let pending = || Ok(None::<u32>);
        let timeout = wait_for_recorder(&closing, Duration::ZERO, pending).unwrap_err();
        assert!(timeout.to_string().contains("did not become ready"));
        let failed =
            wait_for_recorder::<u32>(&closing, STARTUP_TIMEOUT, || anyhow::bail!("failed"));
        assert_eq!(failed.unwrap_err().to_string(), "failed");
        drop(open);
        let closed = wait_for_recorder(&closing, STARTUP_TIMEOUT, pending).unwrap_err();
        assert!(closed.to_string().contains("Dashboard closed"));
    }
}
