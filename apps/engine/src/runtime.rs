mod commands;

use crate::{
    capture::{Capture, CaptureEvent},
    ipc::{self, Reply},
    media_process::media_dir,
    storage::{Library, data_root, settings::load_settings},
    tray,
    updates::{self, Updates},
    work::{Media, MediaJob},
};
use anyhow::{Result, ensure};
use clipp_protocol::{Command, Settings};
use std::{fs, path::PathBuf, sync::mpsc, time::Duration};

pub(crate) enum Event {
    Request(Command, Reply),
    Save,
    Toggle,
    Bookmark,
    Quit,
    Notice(String),
    Updated(Box<Result<updates::Completion>>),
}

struct Engine {
    root: PathBuf,
    settings: Settings,
    capture: Capture,
    media: Media,
    tray: tray::Tray,
    last: String,
    updates: Updates,
}
impl Engine {
    fn commit_update(&mut self, handoff: updates::Prepared) -> Result<()> {
        self.capture.check_update_exports(false)?;
        let prior = self.capture.status();
        let stopped = self.capture.stop();
        let saved = self.collect();
        let commit = (|| {
            stopped?;
            ensure!(saved, "Could not finalize the recording. Setup was skipped");
            self.capture.check_update_exports(true)?;
            self.media.flush()?;
            handoff.commit()
        })();
        if commit.is_err() && prior["active"] == true {
            self.capture.start(&self.settings)?;
            if prior["recording"] == true {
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
        let mut saved = true;
        for event in self.capture.poll() {
            match event {
                CaptureEvent::Completed { path, kind } => {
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
    let library = Library::open(
        root.clone(),
        tools.join("ffmpeg.exe"),
        tools.join("ffprobe.exe"),
    )
    .map_err(anyhow::Error::msg)?;
    let media = Media::new(library, events.clone())?;
    let reader = Library::open_reader(root.clone()).map_err(anyhow::Error::msg)?;
    let mut settings = load_settings(&root)?;
    let mut last = "Ready".to_string();
    // An HWND is valid only for the lifetime of a particular window.
    if settings.target.starts_with("window:") {
        settings.target = "window:0".into();
        settings.replay_enabled = false;
        last = "Select the window again to resume capture".into();
    }
    if let Err(e) = tray.bind(
        &settings.save_hotkey,
        &settings.session_hotkey,
        &settings.bookmark_hotkey,
    ) {
        last = format!("Shortcut error: {e}");
        tray.notify(&last);
    }
    let mut capture = Capture::new(root.clone(), tools)?;
    if settings.replay_enabled
        && let Err(e) = capture.start(&settings)
    {
        last = format!("Capture error: {e}");
        tray.notify(&last);
    }
    let mut engine = Engine {
        updates: Updates::new(&root, events.clone()),
        root,
        settings,
        capture,
        media,
        tray,
        last,
    };
    ipc::serve(reader, events)?;
    loop {
        engine.collect();
        let state = engine.capture.status();
        let event = if state["active"] == true || state["jobs"].as_u64().unwrap_or(0) > 0 {
            match rx.recv_timeout(Duration::from_millis(100)) {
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
                    let result = engine.command(cmd).map_err(|e| format!("{e:#}"));
                    if let Err(e) = &result {
                        engine.note(e.clone())
                    }
                    let _ = reply.send(result);
                }
            }
            action => {
                let cmd = match action {
                    Event::Save => Command::Save {
                        seconds: engine.settings.replay_seconds,
                    },
                    Event::Bookmark => Command::Bookmark,
                    Event::Toggle if state["recording"] == true => Command::StopSession,
                    _ => Command::StartSession,
                };
                if let Err(e) = engine.command(cmd) {
                    engine.note(format!("Recorder error: {e:#}"))
                }
            }
        }
    }
    let stopped = engine.capture.stop();
    engine.collect();
    engine.media.finish();
    engine.tray.close();
    stopped
}
