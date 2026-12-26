use super::Engine;
use crate::{storage::settings::store_settings, tray, work::MediaJob};
use anyhow::{Context, Result, ensure};
use clipp_protocol::{Command, Settings, Status};
use serde_json::{Value, json};
use std::path::Path;

fn local_path(path: &Path) -> Result<()> {
    ensure!(
        clipp_protocol::local_path(path),
        "Choose a file on a local drive"
    );
    Ok(())
}

impl Engine {
    fn status(&mut self) -> Status {
        let mut settings = self.settings.clone();
        // The v1 dashboard rejects unknown fields inside settings but accepts new status fields.
        let options = settings.recording_options.take().unwrap_or_default();
        let encoding = settings.encoding.take().unwrap_or_default();
        let screenshot_hotkey = settings.screenshot_hotkey.take();
        let mut capture = self
            .capture
            .status_for_target(&self.settings.target, self.selected_window.as_deref());
        capture["available_bytes"] = crate::capture::available_space(&self.library_root)
            .ok()
            .into();
        capture["storage_disconnected"] = self
            .settings
            .preferences
            .as_ref()
            .and_then(|p| p.library_folder.as_deref())
            .is_some_and(|p| !p.is_dir())
            .into();
        #[cfg(target_os = "linux")]
        {
            if let Some(enabled) = crate::linux::autostart::enabled() {
                capture["start_at_login"] = enabled.into();
            }
            capture["remembered_display"] = crate::linux::display::remembered(&self.root).into();
        }
        capture["library_folder"] = json!(self.library_root);
        capture["max_filter_games"] = json!(clipp_protocol::MAX_FILTER_GAMES);
        capture["library_bytes"] = json!(
            self.media
                .used_bytes
                .load(std::sync::atomic::Ordering::Acquire)
        );
        let live_window = self.selected_window.as_deref().filter(|w| w.alive());
        let (effective, mode) = super::effective(&self.settings, live_window);
        capture["preset_mode"] = json!(mode);
        capture["effective_replay_seconds"] = json!(effective.replay_seconds);
        capture["effective_quality"] =
            json!(format!("{}p · {} FPS", effective.height, effective.fps));
        if let Some(p) = settings.preset_for(live_window.and_then(|w| w.executable.as_deref())) {
            capture["active_preset"] = json!(p.name);
            capture["preset_microphone"] = json!(p.microphone);
            capture["preset_system_audio"] = json!(p.desktop_audio);
        }
        Status {
            game_presets: Some(std::mem::take(&mut settings.game_presets)),
            preferences: Some(settings.preferences.take().unwrap_or_default()),
            pid: std::process::id(),
            discord_game: Some(settings.discord_game.take().unwrap_or(true)),
            discord_presence: Some(settings.discord_presence.take().unwrap_or(true)),
            start_clips_muted: Some(settings.start_clips_muted.take().unwrap_or(false)),
            playback_volume: Some(settings.playback_volume.take().unwrap_or(100)),
            theme: Some(settings.theme.take().unwrap_or_default()),
            dashboard_hardware_acceleration: Some(
                settings
                    .dashboard_hardware_acceleration
                    .take()
                    .unwrap_or(false),
            ),
            trash_retention_days: Some(settings.trash_retention_days.take().unwrap_or(30)),
            settings,
            recording_options: Some(options),
            encoding: Some(encoding),
            capture,
            jobs: self.media.pending_jobs(),
            render: Some(self.media.render_status()),
            library_revision: self.media.revision(),
            last_event: self.last.clone(),
            update: self.updates.status(),
            screenshot_hotkey,
        }
    }
    fn configure(&mut self, mut next: Settings) -> Result<()> {
        next.discord_game = next
            .discord_game
            .or(self.settings.discord_game)
            .filter(|enabled| !enabled);
        next.discord_presence = next
            .discord_presence
            .or(self.settings.discord_presence)
            .filter(|enabled| !enabled);
        next.start_clips_muted = next
            .start_clips_muted
            .or(self.settings.start_clips_muted)
            .filter(|enabled| *enabled);
        next.playback_volume = next
            .playback_volume
            .or(self.settings.playback_volume)
            .filter(|&volume| volume != 100);
        next.dashboard_hardware_acceleration = next
            .dashboard_hardware_acceleration
            .or(self.settings.dashboard_hardware_acceleration)
            .filter(|enabled| *enabled);
        next.trash_retention_days = next
            .trash_retention_days
            .or(self.settings.trash_retention_days)
            .filter(|&days| days != 30);
        next.theme = next
            .theme
            .or(self.settings.theme)
            .filter(|theme| *theme != Default::default());
        next.encoding = next
            .encoding
            .or(self.settings.encoding)
            .filter(|e| *e != Default::default());
        next.preferences = next
            .preferences
            .or_else(|| self.settings.preferences.clone())
            .filter(|p| *p != Default::default());
        next.recording_options = next
            .recording_options
            .or(self.settings.recording_options)
            .filter(|options| *options != Default::default());
        next.screenshot_hotkey = next
            .screenshot_hotkey
            .or_else(|| self.settings.screenshot_hotkey.clone());
        next.validate()?;
        // A dashboard-only change must leave active capture and registered hotkeys alone.
        if next.theme != self.settings.theme
            || next.dashboard_hardware_acceleration != self.settings.dashboard_hardware_acceleration
        {
            let mut dashboard = self.settings.clone();
            dashboard.theme = next.theme;
            dashboard.dashboard_hardware_acceleration = next.dashboard_hardware_acceleration;
            if next == dashboard {
                store_settings(&self.root, &next)?;
                self.settings = next;
                return Ok(());
            }
        }
        tray::validate(
            &next.save_hotkey,
            &next.session_hotkey,
            &next.bookmark_hotkey,
            next.screenshot_hotkey.as_deref().unwrap_or_default(),
        )?;
        #[cfg(windows)]
        if let Some(window) = &self.selected_window {
            window.normalize(&mut next.target);
        }
        let switching_source = next.target != self.settings.target
            || next.desktop_audio != self.settings.desktop_audio
            || next.microphone != self.settings.microphone;
        if switching_source && self.settings.replay_enabled {
            ensure!(
                !self.capture.state().recording,
                "Stop the current session before changing capture settings"
            );
            // Opening the new input may fail or wait on a permission dialog.
            // Neither rollback nor a recorder restart may resume the old source.
            self.settings.replay_enabled = false;
            let stopped = self.capture.stop_input();
            self.collect();
            store_settings(&self.root, &self.settings)
                .context("Replay stopped, but could not save the change")?;
            stopped?;
            return self
                .apply_capture_settings(next)
                .context("Replay paused. Could not switch capture sources");
        }
        self.apply_capture_settings(next)
    }

    fn apply_capture_settings(&mut self, mut next: Settings) -> Result<()> {
        let keep_auto =
            next.target == clipp_protocol::AUTO_GAME && next.target == self.settings.target;
        let selected_window = if keep_auto {
            self.selected_window.clone().filter(|w| w.alive())
        } else {
            crate::capture::Binding::prepare(
                &mut next.target,
                self.selected_window.as_ref(),
                &self.tray.windows,
            )?
        };
        let (mut old_capture, old_mode) =
            super::effective(&self.settings, self.selected_window.as_deref());
        let (next_capture, next_mode) = super::effective(&next, selected_window.as_deref());
        let graph_options = |s: &Settings| {
            let p = s.preferences.clone().unwrap_or_default();
            (
                p.applications,
                p.game_volume,
                p.talk_key,
                p.separate_tracks,
                s.replay_buffer_seconds(),
            )
        };
        let graph_changed = graph_options(&old_capture) != graph_options(&next_capture);
        old_capture.discord_game = next_capture.discord_game;
        old_capture.discord_presence = next_capture.discord_presence;
        old_capture.start_clips_muted = next_capture.start_clips_muted;
        old_capture.playback_volume = next_capture.playback_volume;
        old_capture.theme = next_capture.theme;
        old_capture.dashboard_hardware_acceleration = next_capture.dashboard_hardware_acceleration;
        old_capture.trash_retention_days = next_capture.trash_retention_days;
        old_capture.preferences = next_capture.preferences.clone();
        let options_changed = !old_capture
            .recording_options
            .unwrap_or_default()
            .same_capture(next_capture.recording_options.unwrap_or_default());
        old_capture.recording_options = next_capture.recording_options;
        old_capture.save_hotkey.clone_from(&next.save_hotkey);
        old_capture.session_hotkey.clone_from(&next.session_hotkey);
        old_capture
            .bookmark_hotkey
            .clone_from(&next.bookmark_hotkey);
        old_capture
            .screenshot_hotkey
            .clone_from(&next.screenshot_hotkey);
        let state = self.capture.state();
        let restart = graph_changed
            || options_changed
            || old_mode != next_mode
            || old_capture != next_capture
            || (next.replay_enabled && !state.active && next == self.settings);
        ensure!(
            !restart || !state.recording,
            "Stop the current session before changing capture settings"
        );
        self.tray.bind(&next)?;
        let apply = (|| -> Result<()> {
            let arm = restart
                && next.replay_enabled
                && next_mode != clipp_protocol::GameMode::Off
                && (next.target != clipp_protocol::AUTO_GAME || selected_window.is_some());
            if restart {
                if state.active {
                    self.capture.stop_input()?;
                    self.collect();
                }
                if arm {
                    self.capture
                        .start(&next_capture, selected_window.as_deref())?;
                }
            }
            store_settings(&self.root, &next)?;
            if arm
                && next_mode == clipp_protocol::GameMode::Session
                && let Err(error) = self.capture.start_session()
            {
                store_settings(&self.root, &self.settings).map_err(|rollback| {
                    anyhow::anyhow!("{error:#}. Could not restore saved settings: {rollback:#}")
                })?;
                return Err(error);
            }
            Ok(())
        })();
        if let Err(e) = apply {
            let _ = self.tray.bind(&self.settings);
            if restart {
                let _ = self.capture.stop_input();
                self.collect();
                if state.active && self.settings.replay_enabled {
                    let (old, _) =
                        super::effective(&self.settings, self.selected_window.as_deref());
                    let _ = self.capture.start(&old, self.selected_window.as_deref());
                }
            }
            return Err(e);
        }
        let prefs = next.preferences.as_ref();
        let wanted = prefs
            .and_then(|p| p.library_folder.as_deref())
            .map(|dir| {
                dir.join(format!(
                    "clipp-rs-library-{}",
                    clipp_protocol::scope().unwrap_or_default()
                ))
            })
            .unwrap_or_else(|| self.root.clone());
        let limit = prefs
            .filter(|_| wanted == self.library_root)
            .map_or(0, |p| p.budget_gib);
        self.media.retention_days.store(
            if wanted == self.library_root {
                next.retention_days()
            } else {
                0
            },
            std::sync::atomic::Ordering::Release,
        );
        self.media
            .budget_gib
            .store(limit, std::sync::atomic::Ordering::Release);
        if next.game_presets != self.settings.game_presets {
            self.capture.set_presets(&next.game_presets);
        }
        if next.target != self.settings.target || next.game_presets != self.settings.game_presets {
            self.game_finder = Default::default();
        }
        self.settings = next;
        // Release an automatic selection only after the new preset is saved.
        // Manually selected windows remain available for screenshots.
        self.selected_window =
            selected_window.filter(|_| !keep_auto || next_mode != clipp_protocol::GameMode::Off);
        self.last = "Capture settings saved".into();
        Ok(())
    }

    fn queue_media(&mut self, job: MediaJob) -> Result<()> {
        self.media.enqueue(job)?;
        self.last = "Library job queued".into();
        Ok(())
    }

    pub(super) fn command(&mut self, cmd: Command) -> Result<Value> {
        match cmd {
            #[cfg(target_os = "linux")]
            Command::Quit => unreachable!("Quit is handled by the engine loop"),
            #[cfg(target_os = "linux")]
            Command::ForgetDisplay => crate::linux::display::save(&self.root, None)?,
            #[cfg(target_os = "linux")]
            Command::SetStartAtLogin { enabled } => crate::linux::autostart::set(enabled)?,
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
                return Ok(serde_json::to_value(self.capture.sources(
                    &self.tray.windows,
                    self.selected_window.as_deref(),
                    &self.settings,
                )?)?);
            }
            Command::Configure { mut settings } => {
                settings
                    .game_presets
                    .clone_from(&self.settings.game_presets);
                self.configure(*settings)?;
            }
            Command::SaveGamePreset { preset } => {
                preset.validate()?;
                let mut next = self.settings.clone();
                let key = clipp_protocol::executable_key(&preset.executable);
                if let Some(saved) = next
                    .game_presets
                    .iter_mut()
                    .find(|p| clipp_protocol::executable_key(&p.executable) == key)
                {
                    *saved = *preset;
                } else {
                    next.game_presets.push(*preset);
                }
                self.configure(next)?;
            }
            Command::RemoveGamePreset { executable } => {
                let mut next = self.settings.clone();
                let key = clipp_protocol::executable_key(&executable);
                next.game_presets
                    .retain(|p| clipp_protocol::executable_key(&p.executable) != key);
                self.configure(next)?;
            }
            Command::RegisterGame { path, name } => {
                crate::capture::games::register(&self.library_root, &path, &name)?;
                self.game_finder = Default::default();
                return Ok(json!({"registered":true}));
            }
            Command::Save { seconds } => {
                ensure!(
                    seconds > 0 && seconds <= self.replay_length(),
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
                self.find_game()?;
                let selector = self
                    .capture
                    .screenshot(&self.settings.target, self.selected_window.as_deref())?;
                self.media.screenshot(
                    &self.library_root,
                    selector,
                    self.selected_window.clone(),
                )?;
                self.last = "Taking screenshot".into();
            }
            Command::StartSession => {
                self.find_game()?;
                let (settings, mode) =
                    super::effective(&self.settings, self.selected_window.as_deref());
                ensure!(
                    mode != clipp_protocol::GameMode::Off,
                    "Recording is off in this game’s preset"
                );
                let state = self.capture.state();
                if state.recording {
                    return Ok(json!({"accepted":true}));
                }
                let started = !state.active;
                if started {
                    self.capture
                        .start(&settings, self.selected_window.as_deref())?;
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
            Command::Render { edit } => {
                if let clipp_protocol::EditOutput::Export { path } = &edit.output {
                    local_path(path)?;
                }
                return Ok(json!({"pid": std::process::id(), "token": self.media.render(edit)?}));
            }
            Command::CancelRender { token } => self.media.cancel_render(token)?,
            Command::Import { path } => {
                local_path(&path)?;
                self.queue_media(MediaJob::Import(path))?;
            }
            Command::Export { id, path } => {
                local_path(&path)?;
                self.queue_media(MediaJob::Export { id, path })?;
            }
            Command::TrashBatch { action } => self.queue_media(MediaJob::TrashBatch(action))?,
            Command::Trash { id } => self.queue_media(MediaJob::Trash(id))?,
            Command::Purge { id } => self.queue_media(MediaJob::Purge(id))?,
            Command::Restore { id } => self.queue_media(MediaJob::Restore(id))?,
            Command::Favorite { .. }
            | Command::List { .. }
            | Command::Games { .. }
            | Command::Browse { .. }
            | Command::Detail { .. }
            | Command::GameNames { .. } => {
                anyhow::bail!("Library command sent to the recorder instead of the catalog worker")
            }
        }
        Ok(json!({"accepted":true}))
    }
}
