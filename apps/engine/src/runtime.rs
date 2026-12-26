mod commands;

use crate::{
    capture::{Binding, Capture, CaptureEvent},
    ipc::{self, Reply},
    media_process::media_dir,
    storage::{Library, data_root, settings::load_settings},
    tray,
    updates::{self, Updates},
    work::{Media, MediaJob},
};
use anyhow::{Result, ensure};
use clipp_protocol::{Command, DEFAULT_SCREENSHOT_HOTKEY, Settings};
use std::{fs, path::PathBuf, sync::mpsc, time::Duration};

pub(crate) enum Event {
    Request(Box<Command>, Reply),
    Save,
    SaveAndBookmark,
    AlternateReplay,
    Toggle,
    Bookmark,
    Screenshot,
    Quit,
    Notice(String),
    Updated(Box<Result<updates::Completion>>),
}

fn shared_capture_key(
    recording: bool,
    seconds: u32,
    mut command: impl FnMut(Command) -> Result<serde_json::Value>,
) -> String {
    let bookmark = recording.then(|| command(Command::Bookmark));
    let replay = match command(Command::Save { seconds }) {
        Ok(_) => "Saving replay".into(),
        Err(error) => format!("Replay error: {error:#}"),
    };
    match bookmark {
        None => replay,
        Some(Ok(_)) => format!("Session bookmarked. {replay}"),
        Some(Err(error)) => format!("Bookmark error: {error:#}. {replay}"),
    }
}

struct Engine {
    game_finder: crate::capture::GameFinder,
    selected_window: Option<std::sync::Arc<Binding>>,
    root: PathBuf,
    library_root: PathBuf,
    settings: Settings,
    capture: Capture,
    media: Media,
    tray: tray::Tray,
    last: String,
    updates: Updates,
}
fn effective(
    settings: &Settings,
    window: Option<&Binding>,
) -> (Settings, clipp_protocol::GameMode) {
    let preset = settings.preset_for(window.and_then(|w| w.executable.as_deref()));
    let mut result = settings.clone();
    result.game_presets.clear();
    if let Some(preset) = preset {
        preset.apply(&mut result);
    }
    (
        result,
        preset.map_or(clipp_protocol::GameMode::Clips, |p| p.mode),
    )
}

impl Engine {
    fn replay_length(&self) -> u32 {
        self.settings
            .preset_for(
                self.selected_window
                    .as_ref()
                    .and_then(|w| w.executable.as_deref()),
            )
            .and_then(|p| p.replay_seconds)
            .unwrap_or(self.settings.replay_seconds)
    }
    fn find_game(&mut self) -> Result<()> {
        if self.settings.target != clipp_protocol::AUTO_GAME
            || self.capture.active()
            || self.selected_window.as_ref().is_some_and(|w| w.alive())
        {
            return Ok(());
        }
        self.selected_window =
            self.game_finder
                .find(&self.tray.windows, &self.library_root, &self.settings)?;
        if self.selected_window.is_some() && self.settings.replay_enabled {
            let (settings, mode) = effective(&self.settings, self.selected_window.as_deref());
            self.capture
                .start_armed(&settings, self.selected_window.as_deref(), mode)?;
        }
        Ok(())
    }

    fn recording_sound(&self) {
        if self
            .settings
            .recording_options
            .unwrap_or_default()
            .recording_sounds
        {
            tray::recording_sound();
        }
    }
    fn commit_update(&mut self, handoff: updates::Prepared) -> Result<()> {
        self.capture.check_update_exports(false)?;
        let prior = self.capture.state();
        let stopped = self.capture.stop();
        let saved = self.collect();
        let commit = (|| {
            stopped?;
            ensure!(saved, "Could not finalize the recording. Setup was skipped");
            self.capture.check_update_exports(true)?;
            self.media.flush()?;
            handoff.commit()
        })();
        if commit.is_err() && prior.active {
            let (settings, _) = effective(&self.settings, self.selected_window.as_deref());
            self.capture
                .start(&settings, self.selected_window.as_deref())?;
            if prior.recording {
                self.capture.start_session()?;
            }
        }
        commit
    }
    fn note(&mut self, text: String) {
        // Keep the reason recording stopped visible after a recovered session is indexed.
        if text.starts_with("Saved ") && self.last.starts_with("Capture error:") {
            return;
        }
        if text.starts_with("Saved ") || text.to_lowercase().contains("error") {
            self.tray.notify(&text)
        }
        self.last = text;
    }
    fn collect(&mut self) -> bool {
        // Explicit stops (including a normal quit) finish before poll.
        // Only a live run ending inside poll represents an interruption.
        #[cfg(target_os = "linux")]
        let was_active = self.capture.active();
        let mut saved = true;
        for event in self.capture.poll() {
            match event {
                CaptureEvent::Completed { path, kind } => {
                    self.recording_sound();
                    if let Err(e) = self.media.enqueue(MediaJob::Recording(path, kind)) {
                        self.media.rescan();
                        self.note(format!(
                            "{e}. Saved file will be indexed in the background."
                        ))
                    }
                }
                CaptureEvent::Error(s) => {
                    saved = false;
                    self.note(format!("Capture error: {s}"));
                }
            }
        }
        #[cfg(target_os = "linux")]
        if was_active
            && !self.capture.active()
            && let Err(error) =
                crate::linux::replay::pause_after_interruption(&self.root, &mut self.settings)
        {
            self.note(format!(
                "{}. Replay stopped, but could not save the change: {error:#}",
                self.last
            ));
            saved = false;
        }
        saved
    }
}

pub(crate) fn run() -> Result<()> {
    let root = data_root()?;
    fs::create_dir_all(&root)?;
    let lease = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join("engine.lock"))?;
    match lease.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    // Setup independently takes the recorder lease. Damaged update metadata must not disable capture.
    if clipp_protocol::installation_in_progress() {
        return Ok(());
    }
    let tools = media_dir()?;
    let (events, rx) = mpsc::sync_channel(32);
    let tray = tray::spawn(events.clone())?;
    let mut settings = load_settings(&root)?;
    let prefs = settings.preferences.clone().unwrap_or_default();
    let mut storage_notice = None;
    let library_root = match prefs.library_folder.as_deref() {
        Some(folder) if folder.is_dir() => {
            folder.join(format!("clipp-rs-library-{}", clipp_protocol::scope()?))
        }
        Some(_) => {
            storage_notice = Some(
                "Recording folder is disconnected. Showing the default library; replay is paused."
                    .to_owned(),
            );
            settings.replay_enabled = false;
            root.clone()
        }
        None => root.clone(),
    };
    let library = Library::open(
        library_root.clone(),
        tools.join(clipp_protocol::media::executable("ffmpeg")),
        tools.join(clipp_protocol::media::executable("ffprobe")),
    )
    .map_err(anyhow::Error::msg)?;
    let retention = if storage_notice.is_none() {
        settings.retention_days()
    } else {
        0
    };
    let media = Media::new(library, events.clone(), retention)?;
    media.budget_gib.store(
        if storage_notice.is_none() {
            prefs.budget_gib
        } else {
            0
        },
        std::sync::atomic::Ordering::Release,
    );
    let reader = Library::open_catalog(library_root.clone()).map_err(anyhow::Error::msg)?;
    let mut last = "Ready".to_string();
    // Window choices are valid only in the recorder that issued them.
    if settings.target.starts_with("window:") {
        settings.target = "window:0".into();
        settings.replay_enabled = false;
        last = "Select the window again to resume capture".into();
    }
    #[cfg(target_os = "linux")]
    if let Some(notice) = crate::capture::Selector::restore_display(&mut settings) {
        settings.replay_enabled = false;
        last = notice.into();
        if let Err(error) = crate::storage::settings::store_settings(&root, &settings) {
            last.push_str(&format!(". Could not save the change: {error:#}"));
        }
    }
    settings
        .screenshot_hotkey
        .get_or_insert_with(|| DEFAULT_SCREENSHOT_HOTKEY.to_owned());
    if let Err(e) = tray.bind(&settings) {
        // A newly introduced F7 binding must never block legacy recording shortcuts.
        if settings
            .screenshot_hotkey
            .as_ref()
            .is_some_and(|key| !key.is_empty())
        {
            let screenshot = settings.screenshot_hotkey.replace(String::new());
            if tray.bind(&settings).is_err() {
                settings.screenshot_hotkey = screenshot;
            }
        }
        last = format!("Shortcut error: {e}");
        tray.notify(&last);
    }
    let mut capture = Capture::new(library_root.clone(), tools)?;
    capture.set_presets(&settings.game_presets);
    if settings.replay_enabled
        && settings.target != clipp_protocol::AUTO_GAME
        && let Err(e) = capture.start(&settings, None)
    {
        last = format!("Capture error: {e}");
        tray.notify(&last);
    }
    let mut engine = Engine {
        game_finder: Default::default(),
        selected_window: None,
        updates: Updates::new(&root, events.clone()),
        root,
        library_root,
        settings,
        capture,
        media,
        tray,
        last: storage_notice.unwrap_or(last),
    };
    let presence = crate::discord::Presence::start(&engine.root);
    let server = ipc::serve(reader, engine.media.revision.clone(), events)?;
    loop {
        engine.collect();
        if let Err(e) = engine.find_game() {
            engine.note(format!("Game capture error: {e:#}"));
        }
        let state = engine.capture.state();
        if let Some(presence) = &presence {
            presence.update(
                &engine.settings,
                state.active,
                state.recording,
                engine.capture.game_key(&engine.settings),
            );
        }
        engine.tray.set_capture_state(state.active, state.recording);
        let timeout = if state.active || state.pending_exports > 0 {
            Some(Duration::from_millis(100))
        } else if engine.settings.replay_enabled
            && engine.settings.target == clipp_protocol::AUTO_GAME
        {
            Some(Duration::from_secs(2))
        } else {
            None
        };
        let event = if let Some(timeout) = timeout {
            match rx.recv_timeout(timeout) {
                Ok(e) => e,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => break,
            }
        } else {
            rx.recv()?
        };
        match event {
            Event::Quit => break,
            Event::Updated(result) => {
                if let Some(ready) = engine.updates.finish(*result) {
                    match engine.commit_update(ready) {
                        Ok(()) => break,
                        Err(error) => {
                            engine.updates.failed(&error);
                            engine.note(format!("Update stopped. {error:#}"));
                        }
                    }
                }
            }
            Event::Notice(s) => engine.note(s),
            Event::Request(cmd, reply) => {
                if !reply.is_closed() {
                    #[cfg(target_os = "linux")]
                    if matches!(*cmd, Command::Quit) {
                        let _ = reply.send(Ok(serde_json::json!({"accepted":true})));
                        break;
                    }
                    let result = engine.command(*cmd).map_err(|e| format!("{e:#}"));
                    if let Err(e) = &result {
                        engine.note(e.clone())
                    }
                    let _ = reply.send(result);
                }
            }
            Event::SaveAndBookmark => {
                let message =
                    shared_capture_key(state.recording, engine.replay_length(), |command| {
                        engine.command(command)
                    });
                engine.note(message);
            }
            action => {
                let save = Command::Save {
                    seconds: engine.replay_length(),
                };
                let result = match action {
                    Event::Save => engine.command(save),
                    Event::AlternateReplay => engine
                        .capture
                        .save(
                            engine
                                .settings
                                .preferences
                                .as_ref()
                                .map_or(0, |p| p.alternate_seconds),
                        )
                        .map(|_| serde_json::Value::Null),
                    Event::Bookmark => engine.command(Command::Bookmark),
                    Event::Screenshot => engine.command(Command::Screenshot),
                    Event::Toggle if state.recording => engine.command(Command::StopSession),
                    Event::Toggle => engine.command(Command::StartSession),
                    _ => unreachable!(),
                };
                if let Err(e) = result {
                    engine.note(format!("Recorder error: {e:#}"))
                }
            }
        }
    }
    // Release queued requests and senders before joining the command server.
    drop(rx);
    if let Some(presence) = presence {
        presence.shutdown();
    }
    let stopped = engine.capture.stop();
    let commands = server.stop();
    engine.collect();
    engine.media.finish();
    engine.tray.close();
    stopped.and(commands)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_key_reports_each_requested_action() {
        for recording in [false, true] {
            for full_bookmarks in [false, true] {
                for full_queue in [false, true] {
                    let mut actions = Vec::new();
                    let outcome = shared_capture_key(recording, 30, |command| {
                        match command {
                            Command::Bookmark => {
                                actions.push("bookmark");
                                ensure!(!full_bookmarks, "bookmark limit");
                            }
                            Command::Save { seconds: 30 } => {
                                actions.push("save");
                                ensure!(!full_queue, "export queue full");
                            }
                            _ => panic!("unexpected command"),
                        }
                        Ok(serde_json::Value::Null)
                    });
                    assert_eq!(
                        actions,
                        if recording {
                            &["bookmark", "save"][..]
                        } else {
                            &["save"]
                        }
                    );
                    assert_eq!(
                        outcome.contains("bookmark limit"),
                        recording && full_bookmarks
                    );
                    assert_eq!(
                        outcome.contains("Session bookmarked"),
                        recording && !full_bookmarks
                    );
                    assert_eq!(outcome.contains("export queue full"), full_queue);
                    assert_eq!(outcome.contains("Saving replay"), !full_queue);
                }
            }
        }
    }
}
