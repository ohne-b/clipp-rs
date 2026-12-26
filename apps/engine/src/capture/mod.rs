pub(crate) mod games;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
mod progress;
mod recovery;
mod spool;
#[cfg(windows)]
mod windows;
pub(crate) use platform::{
    Binding, GameFinder, Selector, WindowOffers, available_space, screenshot,
};
#[cfg(windows)]
use windows as platform;
#[cfg(windows)]
pub use windows::worker;

pub(crate) const FREE_SPACE_RESERVE: u64 = 256 << 20;

use anyhow::{Context, Result, bail, ensure};
use clipp_protocol::{Settings, Sources};
use games::tracking::{Detector, Timeline};
use platform::Encoder;
use serde_json::{Value, json};
use spool::{Job, Segments};
use std::{
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

pub enum CaptureEvent {
    Completed { path: PathBuf, kind: String },
    Error(String),
}

struct Run {
    selector: Selector,
    games: Timeline,
    id: String,
    dir: PathBuf,
    encoder: Encoder,
    segments: Segments,
    first: u32,
    closed: u32,
    retain: u32,
    disk_check: Instant,
    #[cfg(windows)]
    audio_game_check: Option<Instant>,
    backend: &'static str,
    last_frame: u64,
    last_frame_at: Instant,
}
impl Run {
    fn scan(&mut self) {
        let frame = self.encoder.progress.lock().unwrap().frames;
        if self.last_frame != frame {
            self.last_frame = frame;
            self.last_frame_at = Instant::now();
        }
        while self.dir.join(self.segments.part(self.closed)).is_file() {
            self.closed += 1;
        }
    }
    fn stalled(&self) -> bool {
        self.last_frame_at.elapsed() >= Duration::from_secs(2)
    }
    fn position(&self) -> f64 {
        self.encoder.position().clamp(
            self.closed.saturating_sub(1) as f64,
            self.closed as f64 + 1.99,
        )
    }
}
type Export = thread::JoinHandle<Result<(PathBuf, String)>>;
const MAX_JOBS: usize = 8;

pub(crate) struct CaptureState {
    pub active: bool,
    pub recording: bool,
    pub pending_exports: usize,
}

pub struct Capture {
    detector: Detector,
    spool: PathBuf,
    media: PathBuf,
    tools: PathBuf,
    run: Option<Run>,
    jobs: Vec<Job>,
    exporter: Option<(PathBuf, Export)>,
    events: Vec<CaptureEvent>,
}

impl Capture {
    pub fn sources(
        &self,
        offers: &WindowOffers,
        selected: Option<&Binding>,
        settings: &Settings,
    ) -> Result<Sources> {
        platform::sources(
            offers,
            selected,
            self.media.parent().context("Missing library root")?,
            settings,
        )
    }

    fn source(
        current: Option<Selector>,
        target: &str,
        selected: Option<&Binding>,
    ) -> Result<Selector> {
        if let Some(selector) = current {
            selector.check()?;
            return Ok(selector);
        }
        Selector::resolve(target, selected)
    }

    pub(crate) fn screenshot(
        &self,
        target: &str,
        selected: Option<&Binding>,
    ) -> Result<screenshot::Screenshot> {
        let source = Self::source(self.run.as_ref().map(|run| run.selector), target, selected)?;
        screenshot::prepare(source, self.run.as_ref().map(|run| &run.encoder))
    }

    pub fn new(root: PathBuf, tools: PathBuf) -> Result<Self> {
        let media = root.join("media");
        let spool = root.join("spool");
        fs::create_dir_all(&media)?;
        fs::create_dir_all(spool.join("jobs"))?;
        fs::create_dir_all(spool.join("runs"))?;
        let mut capture = Self {
            detector: Detector::new(root),
            spool,
            media,
            tools,
            run: None,
            jobs: vec![],
            exporter: None,
            events: vec![],
        };
        capture.recover()?;
        Ok(capture)
    }

    pub fn set_presets(&mut self, presets: &[clipp_protocol::GamePreset]) {
        self.detector.set_presets(presets);
    }

    pub fn set_replay_limit(&mut self, seconds: u32) {
        if let Some(run) = &mut self.run {
            // The next tick pins pending saves before pruning. A longer
            // buffer fills from the footage still available at run.first.
            run.retain = seconds;
        }
    }

    pub fn start_armed(
        &mut self,
        settings: &Settings,
        selected: Option<&Binding>,
        mode: clipp_protocol::GameMode,
    ) -> Result<()> {
        if mode == clipp_protocol::GameMode::Off {
            return Ok(());
        }
        self.start(settings, selected)?;
        if mode == clipp_protocol::GameMode::Session
            && let Err(error) = self.start_session()
        {
            self.stop_input()?;
            return Err(error);
        }
        Ok(())
    }

    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    pub fn start(&mut self, settings: &Settings, selected: Option<&Binding>) -> Result<()> {
        ensure!(self.run.is_none(), "Capture is already active");
        settings.validate()?;
        let selector = Selector::resolve(&settings.target, selected)?;
        ensure!(
            available_space(&self.spool)? > FREE_SPACE_RESERVE,
            "Capture needs at least 256 MiB free"
        );
        let input = platform::prepare(&self.tools, selector, settings)?;
        let format = settings.encoding.unwrap_or_default().format;
        let mut failures = Vec::new();
        for name in platform::candidates(settings) {
            selector.check()?;
            let initial_exe = self.detector.sample(selector);
            let id = spool::id();
            let dir = self.spool.join("runs").join(&id);
            fs::create_dir(&dir)?;
            let initial_game = initial_exe
                .clone()
                .filter(|exe| self.detector.game(Some(exe.as_path())).is_some());
            match Encoder::spawn(&dir, settings, &input, name, initial_game) {
                Ok(encoder) => {
                    let mut games = Timeline::default();
                    games.observe(0., initial_exe, 0., &self.detector);
                    self.run = Some(Run {
                        selector,
                        games,
                        id,
                        dir,
                        encoder,
                        segments: Segments::for_codec(format.codec()),
                        first: 0,
                        closed: 0,
                        retain: settings.replay_buffer_seconds(),
                        disk_check: Instant::now(),
                        #[cfg(windows)]
                        audio_game_check: (settings.desktop_audio
                            == clipp_protocol::APPLICATION_AUDIO
                            && settings
                                .preferences
                                .as_ref()
                                .is_some_and(|p| p.game_volume.is_some()))
                        .then(Instant::now),
                        backend: platform::backend(selector),
                        last_frame: 0,
                        last_frame_at: Instant::now(),
                    });
                    return Ok(());
                }
                Err(e) => {
                    fs::remove_dir_all(dir)?;
                    let message = format!("{e:#}");
                    if platform::source_failure(&message) {
                        bail!("{message}");
                    }
                    failures.push(format!("{name}: {message}"));
                }
            }
        }
        bail!(
            "Unable to capture with the selected encoder. {}",
            failures.join(" | ")
        )
    }

    pub fn save(&mut self, seconds: u32) -> Result<()> {
        let run = self.run.as_mut().context("Start replay capture first")?;
        ensure!(
            seconds > 0 && seconds <= run.retain,
            "Replay length exceeds the configured buffer"
        );
        ensure!(
            self.jobs.len() < MAX_JOBS,
            "Export queue is full; saved and failed export intents are retained"
        );
        run.scan();
        ensure!(
            !run.stalled(),
            "The source has stopped delivering frames. Resume the selected window or select its display"
        );
        let end = run.position();
        ensure!(end > 0.0, "Waiting for the first video frame");
        let start = ((end - seconds as f64).floor().max(0.) as u32).max(run.first);
        let job = Job::create(
            &self.spool.join("jobs"),
            "Clip",
            run.id.clone(),
            start,
            Some(end),
            run.games.game_between(start as f64, end),
        )?;
        self.jobs.push(job);
        Ok(())
    }

    pub fn start_session(&mut self) -> Result<()> {
        ensure!(
            self.jobs.len() < MAX_JOBS,
            "Export queue is full; saved and failed export intents are retained"
        );
        let run = self
            .run
            .as_mut()
            .context("Start capture before recording a session")?;
        ensure!(
            !self
                .jobs
                .iter()
                .any(|j| !j.failed && j.intent.end.is_none()),
            "A session is already recording"
        );
        run.scan();
        ensure!(
            !run.stalled(),
            "The source has stopped delivering frames. Resume it before starting a session"
        );
        let start = (run.position().floor() as u32).max(run.first);
        run.selector.check()?;
        let exe = self.detector.sample(run.selector);
        self.jobs.push(Job::create(
            &self.spool.join("jobs"),
            "Session",
            run.id.clone(),
            start,
            None,
            self.detector.game(exe.as_deref()).map(|g| g.name.clone()),
        )?);
        Ok(())
    }

    pub fn stop_session(&mut self) -> Result<()> {
        let run = self.run.as_mut().context("Capture is stopped")?;
        let job = self
            .jobs
            .iter_mut()
            .find(|j| !j.failed && j.intent.end.is_none())
            .context("No recording session is active")?;
        run.scan();
        job.finish_at(run.position().max(job.intent.start as f64 + 0.001))
    }

    pub fn bookmark(&mut self) -> Result<()> {
        let run = self.run.as_mut().context("Capture is stopped")?;
        run.scan();
        ensure!(
            !run.stalled(),
            "The capture source is paused. Resume it before adding a bookmark"
        );
        let job = self
            .jobs
            .iter_mut()
            .find(|j| !j.failed && j.intent.end.is_none())
            .context("Start a full-session recording before adding a bookmark")?;
        job.bookmark(run.position())
    }

    fn finish_run(&mut self) -> Result<()> {
        let Some(mut run) = self.run.take() else {
            return Ok(());
        };
        run.scan();
        let requested_end = run.position();
        let stop = run.encoder.finish();
        run.scan();
        let mut protect = false;
        for job in self.jobs.iter_mut().filter(|j| j.intent.run == run.id) {
            if job.failed {
                protect = true;
                continue;
            }
            let end = job
                .intent
                .end
                .unwrap_or(requested_end)
                .min(run.closed as f64);
            let result = (|| -> Result<()> {
                ensure!(
                    end > job.intent.start as f64,
                    "No completed video frames in the requested interval"
                );
                if job.intent.end != Some(end) {
                    job.finish_at(end)?;
                }
                job.pin(&run.dir, run.closed)
            })();
            if let Err(e) = result {
                protect = true;
                job.failed = true;
                self.events.push(CaptureEvent::Error(e.to_string()));
            }
        }
        drop(run.encoder);
        if !protect {
            fs::remove_dir_all(run.dir)?;
        }
        stop
    }

    fn tick(&mut self) -> Result<()> {
        let Some(run) = self.run.as_mut() else {
            return Ok(());
        };
        let dead = run.encoder.child.try_wait()?.is_some();
        let mut why = run.encoder.input_error();
        if dead && why.is_none() {
            why = Some(format!("Capture process exited. {}", run.encoder.message()));
        }
        if let Err(stale) = run.selector.check() {
            why = Some(stale.to_string());
        }
        if run.disk_check.elapsed() >= Duration::from_secs(2) {
            run.disk_check = Instant::now();
            if available_space(&run.dir)? < 192 << 20 {
                why = Some("Capture stopped because storage is nearly full".into());
            }
        }
        if let Some(reason) = why {
            self.events.push(CaptureEvent::Error(reason));
            return self.finish_run();
        }
        run.scan();
        if run.last_frame_at.elapsed() >= Duration::from_secs(3) {
            run.encoder.child.kill()?;
            self.events.push(CaptureEvent::Error("The encoder made no progress for three seconds. Capture stopped and completed segments were retained".into()));
            return self.finish_run();
        }
        let exe = self.detector.sample(run.selector);
        #[cfg(windows)]
        if let Some(next) = &mut run.audio_game_check
            && Instant::now() >= *next
        {
            let game = self
                .detector
                .status_game(Some(run.selector))
                .map(|(path, _)| path);
            run.encoder.set_audio_game(game);
            *next = Instant::now() + Duration::from_secs(1);
        }
        run.games.observe(
            run.position(),
            exe.clone(),
            run.first as f64,
            &self.detector,
        );
        if let Some(game) = self.detector.game(exe.as_deref())
            && let Some(job) = self
                .jobs
                .iter_mut()
                .find(|job| !job.failed && job.intent.end.is_none() && job.intent.game.is_none())
        {
            job.remember_game(&game.name);
        }
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| !j.failed && j.intent.run == run.id)
        {
            job.pin(&run.dir, run.closed)?;
        }
        // Keep one extra GOP for the independently decodable beginning of the oldest replay.
        let first = run.closed.saturating_sub(run.retain + 1);
        while run.first < first {
            fs::remove_file(run.dir.join(run.segments.part(run.first)))?;
            run.first += 1;
        }
        Ok(())
    }

    fn advance_exports(&mut self) {
        if self.exporter.as_ref().is_some_and(|(_, h)| h.is_finished()) {
            let (dir, handle) = self.exporter.take().unwrap();
            match handle
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Export worker stopped")))
            {
                Ok((path, kind)) => {
                    self.events.push(CaptureEvent::Completed { path, kind });
                    self.jobs.retain(|j| j.dir != dir);
                    if let Err(e) = fs::remove_dir_all(dir) {
                        self.events.push(CaptureEvent::Error(format!(
                            "Cleaning completed export: {e}"
                        )));
                    }
                }
                Err(e) => {
                    if let Some(j) = self.jobs.iter_mut().find(|j| j.dir == dir) {
                        j.failed = true;
                    }
                    self.events
                        .push(CaptureEvent::Error(format!("Saving recording: {e:#}")));
                }
            }
        }
        if self.exporter.is_none()
            && let Some(j) = self.jobs.iter().find(|j| j.ready())
        {
            let (dir, tools, media) = (j.dir.clone(), self.tools.clone(), self.media.clone());
            self.exporter = Some((
                dir.clone(),
                thread::spawn(move || spool::export(&dir, &tools, &media)),
            ));
        }
    }

    pub fn poll(&mut self) -> Vec<CaptureEvent> {
        if let Err(e) = self.tick() {
            self.events.push(CaptureEvent::Error(format!("{e:#}")));
            if let Err(e) = self.finish_run() {
                self.events.push(CaptureEvent::Error(format!("{e:#}")));
            }
        }
        self.advance_exports();
        std::mem::take(&mut self.events)
    }

    pub fn stop_input(&mut self) -> Result<()> {
        let result = self.finish_run();
        self.advance_exports();
        result
    }

    pub fn stop(&mut self) -> Result<()> {
        let result = self.stop_input();
        loop {
            self.advance_exports();
            if self.exporter.is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        result
    }

    pub fn check_update_exports(&self, drained: bool) -> Result<()> {
        ensure!(
            self.jobs.iter().all(|job| !drained && !job.failed),
            "A recording export still needs recovery. The update was stopped"
        );
        for entry in fs::read_dir(self.spool.join("jobs"))? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && spool::managed_job(&entry.file_name().to_string_lossy())
            {
                ensure!(
                    !drained && self.jobs.iter().any(|job| job.dir == entry.path()),
                    "A saved recording still needs recovery. The update was stopped"
                );
            }
        }
        Ok(())
    }

    pub fn game_key(&mut self, settings: &Settings) -> Option<&games::GameKey> {
        let selector = self
            .run
            .as_ref()
            .filter(|_| {
                settings.discord_presence.unwrap_or(true) && settings.discord_game.unwrap_or(true)
            })
            .map(|run| run.selector);
        self.detector.presence_key(selector)
    }

    pub fn status_for_target(&mut self, target: &str, selected: Option<&Binding>) -> Value {
        let mut status = self.status();
        #[cfg(windows)]
        let games = true;
        #[cfg(target_os = "linux")]
        let games = !crate::linux::wayland();
        status["game_detection"] = games.into();
        let selector =
            Self::source(self.run.as_ref().map(|run| run.selector), target, selected).ok();
        if let Some((exe, game)) = self.detector.status_game(selector) {
            status["game_executable"] = json!(exe);
            status["game"] = json!(game.name);
            status["game_icon"] = json!(game.icon);
        }
        status
    }

    pub fn state(&self) -> CaptureState {
        let mut state = CaptureState {
            active: self.active(),
            recording: false,
            pending_exports: 0,
        };
        for job in self.jobs.iter().filter(|job| !job.failed) {
            if job.intent.end.is_some() {
                state.pending_exports += 1;
            } else {
                state.recording = state.active;
            }
        }
        state
    }

    fn status(&self) -> Value {
        let state = self.state();
        let mut status = json!({
            "active": state.active, "recording": state.recording, "jobs": state.pending_exports,
            "encoder": "", "frames": 0, "dropped_frames": 0, "duplicated_frames": 0,
            "buffered_seconds": 0,
        });
        if let Some(run) = &self.run {
            let stats = run.encoder.progress.lock().unwrap();
            status["encoder"] = run.encoder.name.clone().into();
            status["backend"] = run.backend.into();
            status["source_stalled"] = run.stalled().into();
            status["frames"] = stats.frames.into();
            status["dropped_frames"] = stats.dropped.into();
            status["duplicated_frames"] = stats.duplicated.into();
            status["buffered_seconds"] = (run.closed - run.first).min(run.retain).into();
            status["encoder_pid"] = run.encoder.child.id().into();
        }
        status
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn active_capture_keeps_its_monitor_when_display_index_changes() {
        let target = "display:4294967295";
        assert!(Capture::source(None, target, None).is_err());
        assert_eq!(
            Capture::source(Some(Selector::Display(42)), target, None).unwrap(),
            Selector::Display(42)
        );
    }
}
