use super::{Prepared, audio, encoding, input::Input};
use crate::capture::progress::Progress;
use anyhow::{Context, Result, bail, ensure};
use clipp_protocol::Settings;
use std::{
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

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
        if let Some(error) = self.audio.iter_mut().find_map(audio::Track::error) {
            return Some(error);
        }
        if self.writer.as_ref()?.is_finished() {
            let result = self.writer.take()?.join().ok()?;
            return result
                .err()
                .map(|e| format!("Capture input: {e:#}. {}", self.message()));
        }
        None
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
