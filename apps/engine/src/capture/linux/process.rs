use super::{Prepared, audio, encoding, input::Input};
use crate::capture::progress::Progress;
use anyhow::{Context, Result, bail, ensure};
use clipp_protocol::Settings;
use std::{
    io,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

fn pipe_closed(error: &anyhow::Error) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(|err| {
        matches!(
            err.kind(),
            io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
        )
    })
}

fn input_failure(
    errors: impl Iterator<Item = anyhow::Error>,
    progress: &Mutex<Progress>,
) -> Option<String> {
    // Losing one source can make FFmpeg close every other input. Report
    // the original failure even if we observed a broken pipe first.
    let error = errors.min_by_key(pipe_closed)?;
    if !pipe_closed(&error) {
        return Some(format!("Capture input: {error:#}"));
    }
    // An encoder can also close its inputs during initialization. Preserve
    // its diagnostics and allow the next encoder to try.
    let details = progress.lock().unwrap().message();
    Some(
        format!("FFmpeg closed an input pipe. {details}")
            .trim_end()
            .into(),
    )
}

pub(in crate::capture) struct Encoder {
    pub child: Child,
    pub progress: Arc<Mutex<Progress>>,
    pub name: String,
    pub(super) input: Arc<Input>,
    audio: Vec<audio::Track>,
    writer: Option<thread::JoinHandle<Result<()>>>,
    stop: mpsc::Sender<()>,
    interval: f64,
}

// Opening PulseAudio and hardware codecs can block the pipe at startup.
// Sample the latest frame on each deadline. FFmpeg uses actual arrival
// timestamps and fills skipped intervals at the requested output rate.
fn feed(input: Arc<Input>, mut pipe: ChildStdin, fps: u32, stop: Receiver<()>) -> Result<()> {
    let origin = Instant::now();
    let mut index = 0u64;
    loop {
        let due = origin + Duration::from_secs_f64(index as f64 / f64::from(fps));
        if !matches!(
            stop.recv_timeout(due.saturating_duration_since(Instant::now())),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            break;
        }
        let frame = if index == 0 {
            input.snapshot()
        } else {
            input.next()?
        };
        frame.write(&mut pipe)?;
        let elapsed = (origin.elapsed().as_secs_f64() * f64::from(fps)) as u64;
        index = (index + 1).max(elapsed);
    }
    Ok(())
}

impl Encoder {
    pub fn spawn(
        dir: &Path,
        settings: &Settings,
        prepared: &Prepared,
        name: &str,
        _game: Option<PathBuf>,
    ) -> Result<Self> {
        let path = clipp_protocol::media::media_dir()?.join("ffmpeg");
        let input = &prepared.video;
        let (mut cmd, audio) =
            encoding::command(&path, &input.snapshot(), settings, &prepared.audio, name)?;
        let mut child = cmd
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .context("Start FFmpeg encoder")?;
        drop(cmd);
        let progress = Progress::watch(child.stderr.take().unwrap());
        let (stop, rx) = mpsc::channel();
        let pipe = child.stdin.take().unwrap();
        let fps = settings.fps;
        let mut encoder = Self {
            child,
            progress,
            name: name.into(),
            input: input.clone(),
            audio,
            writer: None,
            stop,
            interval: (1. / f64::from(fps)).max(0.35),
        };
        let stream = input.clone();
        encoder.writer = Some(
            thread::Builder::new()
                .name("video-input".into())
                .spawn(move || feed(stream, pipe, fps, rx))?,
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if encoder.child.try_wait()?.is_some() {
                bail!("FFmpeg exited. {}", encoder.message())
            }
            if let Some(error) = encoder.input_error() {
                bail!("{error}")
            }
            if encoder.progress.lock().unwrap().frames > 0 {
                return Ok(encoder);
            }
            thread::sleep(Duration::from_millis(20));
        }
        bail!("Encoder produced no video frames. {}", encoder.message())
    }

    pub fn position(&self) -> f64 {
        self.progress.lock().unwrap().position(self.interval)
    }
    pub fn message(&self) -> String {
        self.progress.lock().unwrap().message()
    }

    pub fn input_error(&mut self) -> Option<String> {
        let video = if self.writer.as_ref().is_some_and(|w| w.is_finished()) {
            match self.writer.take()?.join() {
                Ok(result) => result.err(),
                Err(_) => Some(anyhow::anyhow!("Video input worker stopped")),
            }
        } else {
            None
        };
        let audio = self.audio.iter_mut().filter_map(audio::Track::error);
        input_failure(audio.chain(video), &self.progress)
    }

    pub fn finish(&mut self) -> Result<()> {
        let _ = self.stop.send(());
        self.audio.clear();
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(status) = self.child.try_wait()? {
                ensure!(status.success(), "FFmpeg stopped. {}", self.message());
                return Ok(());
            }
            if Instant::now() >= deadline {
                self.child.kill()?;
                self.child.wait()?;
                bail!("Encoder did not finish. Completed segments were retained")
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_pipe_closure_and_device_loss_have_different_retry_rules() {
        let closed = || {
            anyhow::Error::from(io::Error::from(io::ErrorKind::BrokenPipe))
                .context("PulseAudio system input stopped")
        };
        let progress = Mutex::new(Progress::default());
        let message = input_failure([closed()].into_iter(), &progress).unwrap();
        assert!(!super::super::source_failure(&message));

        let lost = anyhow::anyhow!("Microphone disconnected");
        let message = input_failure([closed(), lost].into_iter(), &progress).unwrap();
        assert!(message.contains("Microphone disconnected"));
        assert!(super::super::source_failure(&message));
    }
}
