use super::Engine;
use crate::{storage::settings::store_settings, tray, work::MediaJob};
use anyhow::{Result, ensure};
use clipp_protocol::{Command, Settings, Status};
use serde_json::{Value, json};
use std::path::{Component, Path, Prefix};

fn local_path(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_))),
        "Choose a file on a local drive"
    );
    Ok(())
}

impl Engine {
    fn status(&mut self) -> Status {
        let mut settings = self.settings.clone();
        // The v1 dashboard rejects unknown fields inside settings but accepts new status fields.
        let options = settings.recording_options.take().unwrap_or_default();
        let screenshot_hotkey = settings.screenshot_hotkey.take();
        Status {
            pid: std::process::id(),
            settings,
            recording_options: Some(options),
            capture: self.capture.status_for_target(&self.settings.target),
            jobs: self.media.pending_jobs(),
            library_revision: self.media.revision(),
            last_event: self.last.clone(),
            update: self.updates.status(),
            screenshot_hotkey,
        }
    }
    fn configure(&mut self, mut next: Settings) -> Result<()> {
        next.recording_options = next
            .recording_options
            .or(self.settings.recording_options)
            .filter(|options| *options != Default::default());
        next.screenshot_hotkey = next
            .screenshot_hotkey
            .or_else(|| self.settings.screenshot_hotkey.clone());
        next.validate()?;
        tray::validate(
            &next.save_hotkey,
            &next.session_hotkey,
            &next.bookmark_hotkey,
            next.screenshot_hotkey.as_deref().unwrap_or_default(),
        )?;
        if let Some(window) = &self.selected_window {
            window.normalize(&mut next.target);
        }
        let mut old_capture = self.settings.clone();
        let options_changed = !old_capture
            .recording_options
            .unwrap_or_default()
            .same_capture(next.recording_options.unwrap_or_default());
        old_capture.recording_options = next.recording_options;
        old_capture.save_hotkey.clone_from(&next.save_hotkey);
        old_capture.session_hotkey.clone_from(&next.session_hotkey);
        old_capture
            .bookmark_hotkey
            .clone_from(&next.bookmark_hotkey);
        old_capture
            .screenshot_hotkey
            .clone_from(&next.screenshot_hotkey);
        let status = self.capture.status();
        let recording = status["recording"].as_bool().unwrap_or(false);
        let active = status["active"].as_bool().unwrap_or(false);
        let restart = options_changed
            || old_capture != next
            || (next.replay_enabled && !active && next == self.settings);
        ensure!(
            !restart || !recording,
            "Stop the current session before changing capture settings"
        );
        let selected_window = crate::capture::Binding::prepare(
            &mut next.target,
            self.selected_window.as_ref(),
            &self.tray.windows,
        )?;
        self.tray.bind(&next)?;
        let apply = (|| -> Result<()> {
            if restart {
                if active {
                    self.capture.stop_input()?;
                    self.collect();
                }
                if next.replay_enabled {
                    self.capture.start(&next)?;
                }
            }
            store_settings(&self.root, &next)
        })();
        if let Err(e) = apply {
            let _ = self.tray.bind(&self.settings);
            if restart {
                let _ = self.capture.stop_input();
                self.collect();
                if active && self.settings.replay_enabled {
                    let _ = self.capture.start(&self.settings);
                }
            }
            return Err(e);
        }
        self.settings = next;
        self.selected_window = selected_window;
        self.last = "Capture settings saved".into();
        Ok(())
    }
    pub(super) fn command(&mut self, cmd: Command) -> Result<Value> {
        match cmd {
            Command::Status => return Ok(serde_json::to_value(self.status())?),
            Command::CheckForUpdates => self.updates.check()?,
            Command::SetUpdateChannel { allow_prereleases } => {
                self.updates.preferences(Some(allow_prereleases), None)?
            }
            Command::SetAutoUpdateCheck { enabled } => {
                self.updates.preferences(None, Some(enabled))?
            }
            Command::DownloadUpdate => self.updates.download()?,
            Command::CancelUpdate => self.updates.cancel()?,
            Command::InstallUpdate => self.updates.install()?,
            Command::Sources => {
                return Ok(serde_json::to_value(
                    self.capture
                        .sources(&self.tray.windows, self.selected_window.as_deref())?,
                )?);
            }
            Command::Configure { settings } => self.configure(settings)?,
            Command::RegisterGame { path, name } => {
                crate::capture::games::register(&self.root, &path, &name)?;
                return Ok(json!({"registered":true}));
            }
            Command::Save { seconds } => {
                ensure!(
                    seconds > 0 && seconds <= self.settings.replay_seconds,
                    "Replay length exceeds configured buffer"
                );
                self.capture.save(seconds)?;
                self.last = "Saving replay".into();
            }
            Command::Bookmark => {
                self.capture.bookmark()?;
                self.last = "Session bookmarked".into();
            }
            Command::Screenshot => {
                let selector = self.capture.screenshot_selector(&self.settings.target)?;
                self.media
                    .screenshot(&self.root, selector, self.selected_window.clone())?;
                self.last = "Taking screenshot".into();
            }
            Command::StartSession => {
                let started = self.capture.status()["active"] != true;
                if started {
                    self.capture.start(&self.settings)?;
                }
                if let Err(e) = self.capture.start_session() {
                    if started {
                        let _ = self.capture.stop_input();
                    }
                    return Err(e);
                }
                self.last = "Session recording".into();
                self.recording_sound();
            }
            Command::StopSession => {
                self.capture.stop_session()?;
                if !self.settings.replay_enabled {
                    self.capture.stop_input()?;
                }
                self.last = "Finalizing session".into();
            }
            job => {
                if let Command::Import { path } | Command::Export { path, .. } = &job {
                    local_path(path)?;
                }
                self.media.enqueue(MediaJob::Command(job))?;
                self.last = "Library job queued".into();
            }
        }
        Ok(json!({"accepted":true}))
    }
}
