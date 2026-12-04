use super::audio::Audio;
use crate::media_process::{media_command, supervise};
use anyhow::{Context, Result, bail};
use clipp_protocol::Settings;
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Write},
    os::windows::io::OwnedHandle,
    path::Path,
    process::{Child, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Progress {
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
    pub name: String,
}

impl Encoder {
    pub fn spawn(dir: &Path, settings: &Settings, source: &str, name: &str) -> Result<Self> {
        let sound = !settings.desktop_audio.is_empty() || !settings.microphone.is_empty();
        let origin = Instant::now();
        let wall_us = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros();
        let mut cmd = media_command(&std::env::current_exe()?);
        cmd.current_dir(dir)
            .args([
                "--capture-worker",
                source,
                name,
                &settings.width.to_string(),
                &settings.height.to_string(),
                &settings.fps.to_string(),
                &settings.bitrate_kbps.to_string(),
                if sound { "1" } else { "0" },
                &wall_us.to_string(),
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
            audio: None,
            name: name.into(),
        };
        if sound {
            encoder.audio = Some(Audio::start(
                encoder.child.stdin.take().unwrap(),
                settings.desktop_audio.clone(),
                settings.microphone.clone(),
                origin,
            )?);
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if encoder.child.try_wait()?.is_some() {
                bail!("{}", encoder.message());
            }
            if encoder.progress.lock().unwrap().frames > 0 {
                return Ok(encoder);
            }
            thread::sleep(Duration::from_millis(25));
        }
        bail!(
            "No frames from selected capture target within five seconds. {}",
            encoder.message()
        )
    }

    pub fn position(&self) -> f64 {
        let p = self.progress.lock().unwrap();
        p.time
            + p.updated
                .map_or(0.0, |t| t.elapsed().as_secs_f64().min(0.35))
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
        if let Some(audio) = &self.audio {
            audio.signal();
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
            audio.signal();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
