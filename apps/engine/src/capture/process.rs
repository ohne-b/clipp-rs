use super::{Selector, audio::Audio};
use crate::media_process::{media_command, supervise};
use anyhow::{Context, Result, bail};
use clipp_protocol::Settings;
use memmap2::MmapMut;
use std::{
    collections::VecDeque,
    fs::OpenOptions,
    io::{BufRead, BufReader, Write},
    os::windows::io::OwnedHandle,
    path::Path,
    process::{Child, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

// The cutoff is independent of the PCM pipe, which can still contain audio when Stop is pressed.
pub(super) struct StopClock(MmapMut);

impl StopClock {
    pub fn open(dir: &Path, create: bool) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(create)
            .open(dir.join("stop-clock"))?;
        if create {
            (&file).write_all(&u64::MAX.to_ne_bytes())?;
        }
        anyhow::ensure!(file.metadata()?.len() == 8, "Invalid capture stop clock");
        // Windows keeps the mapped file's size fixed. Both processes use only aligned atomic access.
        Ok(Self(unsafe { MmapMut::map_mut(&file)? }))
    }

    fn value(&self) -> &AtomicU64 {
        unsafe { &*self.0.as_ptr().cast::<AtomicU64>() }
    }

    pub fn deadline(&self) -> u64 {
        self.value().load(Ordering::Acquire)
    }

    fn stop_at(&self, elapsed: Duration) {
        self.value()
            .store(elapsed.as_micros() as u64, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Progress {
    source_ready: bool,
    encoder_ready: bool,
    pub frames: u64,
    pub dropped: u64,
    pub duplicated: u64,
    pub time: f64,
    pub updated: Option<Instant>,
    log: VecDeque<String>,
}

pub(super) struct Encoder {
    pub child: Child,
    _guard: OwnedHandle,
    audio: Option<Audio>,
    pub progress: Arc<Mutex<Progress>>,
    progress_interval: f64,
    origin: Instant,
    cutoff: StopClock,
    pub name: String,
}

impl Encoder {
    pub fn set_audio_game(&self, exe: Option<std::path::PathBuf>) {
        if let Some(audio) = &self.audio {
            *audio.game.lock().unwrap() = exe;
        }
    }
    pub fn spawn(
        dir: &Path,
        settings: &Settings,
        source: Selector,
        name: &str,
        initial_game: Option<std::path::PathBuf>,
    ) -> Result<Self> {
        let sound = !settings.desktop_audio.is_empty() || !settings.microphone.is_empty();
        let cutoff = StopClock::open(dir, true)?;
        let origin = Instant::now();
        let wall_us = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros();
        let mut cmd = media_command(&std::env::current_exe()?);
        cmd.current_dir(dir)
            .args([
                "--capture-worker",
                &serde_json::to_string(&source)?,
                name,
                &settings.width.to_string(),
                &settings.height.to_string(),
                &settings.fps.to_string(),
                &settings.bitrate_kbps.to_string(),
                if !sound {
                    "0"
                } else if settings
                    .preferences
                    .as_ref()
                    .is_some_and(|p| p.separate_tracks)
                {
                    "3"
                } else {
                    "1"
                },
                &wall_us.to_string(),
                &settings
                    .recording_options
                    .unwrap_or_default()
                    .capture_cursor
                    .to_string(),
            ])
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null());
        let mut child = cmd.spawn().context("Launching native capture worker")?;
        let guard = supervise(&mut child)?;
        let progress = Arc::new(Mutex::new(Progress::default()));
        let reader = BufReader::new(child.stderr.take().unwrap());
        let stats = progress.clone();
        thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                let mut p = stats.lock().unwrap();
                match line.split_once('=') {
                    Some(("source_ready", "1")) => p.source_ready = true,
                    Some(("encoder_ready", "1")) => p.encoder_ready = true,
                    Some(("frame", v)) => p.frames = v.parse().unwrap_or(p.frames),
                    Some(("drop_frames", v)) => p.dropped = v.parse().unwrap_or(p.dropped),
                    Some(("dup_frames", v)) => p.duplicated = v.parse().unwrap_or(p.duplicated),
                    Some(("out_time_us", v)) => {
                        if let Ok(us) = v.parse::<i64>() {
                            p.time = (us.max(0) as f64) / 1e6;
                            p.updated = Some(Instant::now());
                        }
                    }
                    _ if line.starts_with('[') || !line.contains('=') => {
                        if p.log.len() == 12 {
                            p.log.pop_front();
                        }
                        p.log.push_back(line);
                    }
                    _ => {}
                }
            }
        });
        let mut encoder = Self {
            child,
            _guard: guard,
            progress,
            progress_interval: (1.0 / f64::from(settings.fps)).max(0.35),
            origin,
            cutoff,
            audio: None,
            name: name.strip_suffix("-nv12").unwrap_or(name).into(),
        };
        if sound {
            encoder.audio = Some(Audio::start(
                encoder.child.stdin.take().unwrap(),
                settings,
                origin,
                initial_game,
            )?);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if encoder.child.try_wait()?.is_some() {
                bail!("{}", encoder.message());
            }
            if encoder.progress.lock().unwrap().encoder_ready {
                return Ok(encoder);
            }
            thread::sleep(Duration::from_millis(25));
        }
        if encoder.progress.lock().unwrap().source_ready {
            bail!(
                "Encoder produced no video frames within five seconds. {}",
                encoder.message()
            );
        }
        bail!(
            "No frames from selected capture target within five seconds. {}",
            encoder.message()
        )
    }

    pub fn position(&self) -> f64 {
        let p = self.progress.lock().unwrap();
        p.time
            + p.updated.map_or(0.0, |t| {
                t.elapsed().as_secs_f64().min(self.progress_interval)
            })
    }
    pub fn message(&self) -> String {
        self.progress
            .lock()
            .unwrap()
            .log
            .iter()
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
    }
    pub fn audio_error(&self) -> Option<String> {
        self.audio.as_ref()?.failure.lock().unwrap().take()
    }
    pub fn finish(&mut self) -> Result<()> {
        let end = Instant::now();
        self.cutoff.stop_at(end.duration_since(self.origin));
        if let Some(audio) = &self.audio {
            audio.signal(end);
        } else if let Some(mut stdin) = self.child.stdin.take() {
            let _ = stdin.write_all(b"q\n");
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if let Some(exit) = self.child.try_wait()? {
                if exit.success() {
                    return Ok(());
                }
                bail!("Capture stopped with {exit}. {}", self.message());
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.child.kill()?;
        self.child.wait()?;
        bail!("Capture target stopped delivering frames. Completed segments were retained")
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if let Some(audio) = &self.audio {
            audio.signal(Instant::now());
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopping_is_visible_to_the_worker_before_the_audio_pipe_closes() -> Result<()> {
        let run = tempfile::tempdir()?;
        let controller = StopClock::open(run.path(), true)?;
        let worker = StopClock::open(run.path(), false)?;
        assert_eq!(worker.deadline(), u64::MAX);
        controller.stop_at(Duration::from_micros(123_456));
        assert_eq!(worker.deadline(), 123_456);
        Ok(())
    }
}
