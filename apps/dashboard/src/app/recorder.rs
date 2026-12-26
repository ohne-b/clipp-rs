use super::{App, message};
use crate::{
    Dashboard, Shortcuts,
    features::settings,
    platform::client::{Browse, Job},
};
use clipp_protocol::{Command, Sources, Status};
use slint::ComponentHandle;

impl App {
    // Keep the latest queued choice visible across intermediate recorder replies.
    // Capture readiness and clip saving still follow confirmed status only.
    fn sync_pending_settings(&self, ui: &Dashboard) {
        let selected = self.submitted_settings.as_ref().or(self.settings.as_ref());
        ui.set_buffer_active(ui.get_connected() && selected.is_some_and(|s| s.replay_enabled));
        let acceleration = selected.and_then(|s| s.dashboard_hardware_acceleration);
        let store = ui.global::<crate::Store>();
        store.set_has_hardware_acceleration(acceleration.is_some());
        store.set_hardware_acceleration(acceleration.unwrap_or(false));
        let theme = selected.and_then(|s| s.theme);
        store.set_has_theme(theme.is_some());
        crate::platform::frame::set_theme(ui, theme.unwrap_or_default());
    }

    pub(super) fn toggle_hardware_acceleration(&mut self, ui: &Dashboard) {
        if let Some(base) = self.submitted_settings.as_ref().or(self.settings.as_ref())
            && let Some(enabled) = base.dashboard_hardware_acceleration
        {
            let mut next = base.clone();
            next.dashboard_hardware_acceleration = Some(!enabled);
            self.submit_settings(ui, next);
        }
    }

    pub(super) fn select_theme(&mut self, ui: &Dashboard, index: i32) {
        use clipp_protocol::AppTheme;
        let choices = [AppTheme::Default, AppTheme::OhneB, AppTheme::Oled];
        if let Some(&theme) = choices.get(index as usize)
            && let Some(base) = self.submitted_settings.as_ref().or(self.settings.as_ref())
            && base.theme.is_some()
        {
            let mut next = base.clone();
            next.theme = Some(theme);
            self.submit_settings(ui, next);
        }
    }

    pub(super) fn toggle_buffer(&mut self, ui: &Dashboard) {
        if let Some(base) = self.submitted_settings.as_ref().or(self.settings.as_ref()) {
            let mut next = base.clone();
            next.replay_enabled = !base.replay_enabled;
            self.submit_settings(ui, next);
        }
    }

    pub(super) fn save_clip(&self, ui: &Dashboard) {
        if self.settings.is_some() {
            self.request(
                ui,
                Command::Save {
                    seconds: ui.get_replay_duration() as u32,
                },
            );
        }
    }

    pub(super) fn toggle_session(&self, ui: &Dashboard) {
        let command = if ui.get_session_active() {
            Command::StopSession
        } else {
            Command::StartSession
        };
        self.request(ui, command);
    }

    pub(super) fn update_status(&mut self, ui: &Dashboard, status: Status) {
        let fresh = !ui.get_connected();
        let active = status.capture["active"].as_bool().unwrap_or(false);
        let game = status.capture["game"].as_str().unwrap_or_default();
        let store = ui.global::<crate::Store>();
        store.set_remembered_display(status.capture["remembered_display"] == true);
        let autostart = status.capture["start_at_login"].as_bool();
        store.set_has_autostart(autostart.is_some());
        store.set_start_at_login(autostart.unwrap_or(false));
        let new_storage_warning = update_storage(&store, &status);
        store.set_game_filter_limit(
            status.capture["max_filter_games"]
                .as_u64()
                .unwrap_or(1)
                .clamp(1, clipp_protocol::MAX_FILTER_GAMES as u64) as i32,
        );
        store.set_supports_games(status.capture["game_detection"].as_bool().unwrap_or(false));
        if game != store.get_detected_game().as_str() {
            store.set_detected_game(game.into());
            let icon = status.capture["game_icon"]
                .as_str()
                .and_then(|p| slint::Image::load_from_path(std::path::Path::new(p)).ok());
            store.set_detected_game_icon(if game.is_empty() {
                slint::Image::default()
            } else {
                icon.unwrap_or_else(|| store.get_fallback_game_icon())
            });
        }
        self.preset_status(ui, status.game_presets);
        store.set_detected_executable(
            status.capture["game_executable"]
                .as_str()
                .unwrap_or_default()
                .into(),
        );
        store.set_active_preset(
            status.capture["active_preset"]
                .as_str()
                .unwrap_or_default()
                .into(),
        );
        let off = status.capture["preset_mode"] == "off";
        store.set_preset_off(off);
        let source_label = |key: &str, list: &[clipp_protocol::Choice]| {
            status.capture[key]
                .as_str()
                .map_or_else(Default::default, |id| {
                    list.iter()
                        .find(|c| c.id == id)
                        .map_or(
                            if id.is_empty() {
                                "Off"
                            } else {
                                "Preset device"
                            },
                            |c| c.label.as_str(),
                        )
                        .into()
                })
        };
        store.set_preset_mic_label(source_label("preset_microphone", &self.sources.microphones));
        store.set_preset_system_label(source_label(
            "preset_system_audio",
            &self.sources.desktop_audio,
        ));
        let recording = status.capture["recording"].as_bool().unwrap_or(false);
        let replay = status.settings.replay_enabled;
        ui.set_connecting(false);
        ui.set_connected(true);
        ui.set_session_active(recording);
        ui.set_can_save(active && (replay || recording));
        let title = if recording {
            "Recording session"
        } else if off {
            "Recording is off for this game"
        } else if active && replay {
            "Replay buffer active"
        } else if status.settings.target == clipp_protocol::AUTO_GAME && game.is_empty() {
            "Waiting for a game"
        } else if replay && status.settings.target == clipp_protocol::AUTO_GAME {
            "Replay paused"
        } else if replay {
            "Starting replay buffer"
        } else {
            "Ready to capture"
        };
        ui.set_status_title(title.into());
        if self.settings.is_none() {
            let volume = status.settings.playback_volume.unwrap_or(100);
            store.set_playback_volume(i32::from(volume));
            if volume > 0 {
                self.last_audible_volume = volume;
            }
        }
        if fresh {
            message(ui, "");
            if self.browse != Browse::default() {
                self.send(ui, Job::Browse(self.browse.clone()));
            }
            if let Some(id) = self.pending_clip.take() {
                self.open(ui, &id);
            }
        }
        if status.last_event != self.last_event && needs_notice(&status.last_event) {
            message(ui, status.last_event.as_str());
        }
        if let Some(warning) = new_storage_warning {
            message(ui, warning);
        }
        self.render_status(ui, status.pid, status.render);
        self.last_event = status.last_event;
        self.show_update(ui, status.update, fresh);

        let shortcuts = Shortcuts::from(&status.settings);
        if fresh || shortcuts != ui.get_saved_shortcuts() {
            if let Some(old) = &mut self.settings {
                // A shortcut-only update must preserve unsaved capture form edits.
                shortcuts.apply(old);
            }
            settings::populate_shortcuts(ui, &status.settings, shortcuts);
        }
        if let Some(old) = &mut self.settings
            && self.pending_settings == 0
            && old.microphone != status.settings.microphone
        {
            let store = ui.global::<crate::Store>();
            let follows_saved = ui.get_mic_index() == store.get_active_microphone();
            settings::active_sources(ui, &status.settings, &self.sources);
            if follows_saved {
                ui.set_mic_index(store.get_active_microphone());
            }
            old.microphone.clone_from(&status.settings.microphone);
        }
        let refresh_settings = fresh
            || self.settings.as_mut().is_none_or(|old| {
                old.replay_enabled = replay;
                *old != status.settings
            });
        let current = self.settings.insert(status.settings);
        if refresh_settings {
            if self.pending_settings == 0 {
                self.settings_choices = settings::populate(ui, current, &mut self.sources);
            } else {
                settings::capture_caption(ui, current, &self.sources);
            }
        }
        if let Some(n) = status.capture["effective_replay_seconds"].as_u64() {
            ui.set_replay_duration(n as i32);
        }
        if let Some(q) = status.capture["effective_quality"].as_str() {
            store.set_recording_quality(q.into());
        }
        self.sync_pending_settings(ui);
    }

    pub(super) fn refresh_sources(&mut self, ui: &Dashboard, force: bool) {
        if (force
            || self
                .sources_checked
                .is_none_or(|t| t.elapsed().as_secs() >= 10))
            && self.send(ui, Job::Sources)
        {
            self.sources_checked = Some(std::time::Instant::now());
        }
    }

    pub(super) fn update_sources(&mut self, ui: &Dashboard, sources: Sources) {
        self.sources_checked = Some(std::time::Instant::now());
        if let Some(settings) = &self.settings {
            settings::update_sources(ui, settings, &mut self.sources, sources);
        }
    }

    pub(super) fn save_settings(&mut self, ui: &Dashboard) {
        if let Some(base) = self.submitted_settings.as_ref().or(self.settings.as_ref()) {
            self.submit_settings(
                ui,
                settings::read(ui, base.clone(), &self.sources, &self.settings_choices),
            );
        }
    }

    pub(super) fn submit_settings(&mut self, ui: &Dashboard, next: clipp_protocol::Settings) {
        let Some(base) = self.submitted_settings.as_ref().or(self.settings.as_ref()) else {
            return;
        };
        if *base == next {
            return;
        }
        if let Err(e) = next.validate() {
            message(ui, e.to_string());
        } else if self.send(ui, Job::Settings(Box::new((base.clone(), next.clone())))) {
            self.pending_settings += 1;
            self.submitted_settings = Some(next);
            self.sync_pending_settings(ui);
            return;
        }
        self.settings_choices = settings::populate(ui, base, &mut self.sources);
    }

    pub(super) fn settings_result(&mut self, ui: &Dashboard, result: Result<(), String>) {
        self.pending_settings -= 1;
        if self.pending_settings == 0 {
            let submitted = self.submitted_settings.take();
            self.sync_pending_settings(ui);
            if let Some(current) = &self.settings
                && (result.is_err() || Some(current) != submitted.as_ref())
            {
                self.settings_choices = settings::populate(ui, current, &mut self.sources);
            }
        }
        if let Err(e) = result {
            message(ui, e);
        }
    }

    pub(super) fn save_shortcuts(&self, ui: &Dashboard) {
        if ui.get_connected() && !ui.get_shortcuts_pending() {
            ui.set_shortcuts_pending(self.send(ui, Job::SaveShortcuts(ui.get_shortcut_draft())));
        }
    }
}

fn storage_size(bytes: Option<u64>, suffix: &str) -> String {
    match bytes {
        None => String::new(),
        Some(0) => format!("0 B {suffix}"),
        Some(n) => format!("{} {suffix}", crate::features::library::file_size(n)),
    }
}

// Show how much of the space available to the library is occupied by saved media.
// A missing disk reading or a zero total cannot be represented as a percentage.
fn storage_fraction(used: Option<u64>, free: Option<u64>) -> Option<f32> {
    let used = used? as f64;
    let total = used + free? as f64;
    (total > 0.0).then(|| (used / total) as f32)
}

fn update_storage(store: &crate::Store<'_>, status: &Status) -> Option<&'static str> {
    let capture = &status.capture;
    store.set_library_path(
        capture["library_folder"]
            .as_str()
            .unwrap_or_default()
            .into(),
    );
    let used = capture["library_bytes"].as_u64();
    let free = capture["available_bytes"].as_u64();
    store.set_storage_used(storage_size(used, "used").into());
    store.set_storage_free(storage_size(free, "free").into());
    store.set_storage_fraction(storage_fraction(used, free).unwrap_or(-1.0));
    let warning = if capture["storage_disconnected"] == true {
        "Recording folder disconnected. Reconnect it or choose another folder."
    } else if free.is_some_and(|n| n < 512 << 20) {
        "Recording drive is low on space."
    } else {
        ""
    };
    let changed = store.get_storage_warning() != warning;
    store.set_storage_warning(warning.into());
    (changed && !warning.is_empty()).then_some(warning)
}

fn needs_notice(event: &str) -> bool {
    if event.starts_with("Saved ") {
        return event.contains("Storage limit");
    }
    !matches!(
        event,
        "" | "Ready"
            | "Capture settings saved"
            | "Saving replay"
            | "Session bookmarked"
            | "Session bookmarked. Saving replay"
            | "Taking screenshot"
            | "Session recording"
            | "Finalizing session"
            | "Library job queued"
            | "Favorites updated"
            | "Moved to Trash"
            | "Restored from Trash"
            | "Deleted from Trash"
            | "Original file exported"
            | "Import complete"
            | "Already in the library"
    )
}

#[cfg(test)]
mod tests {
    use super::{storage_fraction, storage_size};

    #[test]
    fn storage_readings_distinguish_missing_from_zero() {
        assert_eq!(storage_size(None, "used"), "");
        assert_eq!(storage_size(Some(0), "free"), "0 B free");
        assert_eq!(storage_fraction(None, Some(40)), None);
        assert_eq!(storage_fraction(Some(10), None), None);
        assert_eq!(storage_fraction(Some(0), Some(0)), None);
    }

    #[test]
    fn storage_meter_spans_empty_to_full_without_integer_overflow() {
        assert_eq!(storage_fraction(Some(0), Some(10)), Some(0.0));
        assert_eq!(storage_fraction(Some(2), Some(6)), Some(0.25));
        assert_eq!(storage_fraction(Some(u64::MAX), Some(u64::MAX)), Some(0.5));
        assert_eq!(storage_fraction(Some(10), Some(0)), Some(1.0));
    }

    #[test]
    fn dashboard_acceleration_is_optional_and_rolls_back_on_save_failure() -> anyhow::Result<()> {
        use super::{Job, settings};
        use crate::{AppPage, SettingsSection, Store, app};
        use clipp_protocol::{AppTheme, Settings};
        use slint::ComponentHandle;
        use std::sync::mpsc;

        let ui = crate::test_dashboard()?;
        let (tx, jobs) = mpsc::sync_channel(4);
        let app = app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
        let store = ui.global::<Store>();
        ui.window().set_size(slint::LogicalSize::new(1170., 900.));
        ui.set_connected(true);
        store.set_page(AppPage::Settings);
        store.set_settings_section(SettingsSection::Alerts);
        store.set_has_presets(true);
        let mut base = Settings {
            theme: Some(AppTheme::Default),
            preferences: Some(Default::default()),
            start_clips_muted: Some(false),
            recording_options: Some(Default::default()),
            discord_presence: Some(true),
            discord_game: Some(true),
            ..Default::default()
        };
        app.borrow_mut().settings = Some(base.clone());
        app.borrow().sync_pending_settings(&ui);
        assert!(!store.get_has_hardware_acceleration());
        store.invoke_toggle_hardware_acceleration();
        assert!(jobs.try_recv().is_err());

        base.dashboard_hardware_acceleration = Some(false);
        app.borrow_mut().settings = Some(base.clone());
        app.borrow().sync_pending_settings(&ui);
        settings::populate(&ui, &base, &mut app.borrow_mut().sources);
        assert!(store.get_has_hardware_acceleration());
        assert!(!store.get_hardware_acceleration());
        ui.show()?;
        let image = ui.window().take_snapshot()?;
        if let Some(path) = std::env::var_os("CLIPP_TEST_GENERAL_PNG") {
            image::save_buffer(
                path,
                image.as_bytes(),
                image.width(),
                image.height(),
                image::ColorType::Rgba8,
            )?;
        }
        use slint::platform::{PointerEventButton, WindowEvent};
        let position = slint::LogicalPosition::new(976., 346.);
        let button = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        assert!(store.get_hardware_acceleration());
        let Job::Settings(edit) = jobs.try_recv()? else {
            anyhow::bail!("Expected dashboard edit")
        };
        assert_eq!(edit.0, base);
        let mut current = base.clone();
        current.replay_enabled = !base.replay_enabled;
        settings::apply_edit(&mut current, &edit.0, edit.1);
        assert_ne!(current.replay_enabled, base.replay_enabled);
        assert_eq!(current.dashboard_hardware_acceleration, Some(true));
        app.borrow_mut()
            .settings_result(&ui, Err("Write failed".into()));
        assert!(!store.get_hardware_acceleration());
        Ok(())
    }

    #[test]
    fn theme_picker_keeps_the_latest_edit_and_rolls_back_a_failed_save() -> anyhow::Result<()> {
        use super::{Job, settings};
        use crate::{AppPage, SettingsSection, Store, Theme, app};
        use clipp_protocol::{AppTheme, Settings};
        use slint::{
            ComponentHandle,
            platform::{Key, PointerEventButton, WindowEvent},
        };
        use std::sync::mpsc;

        let ui = crate::test_dashboard()?;
        let (tx, jobs) = mpsc::sync_channel(4);
        let app = app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
        let store = ui.global::<Store>();
        let theme = ui.global::<Theme>();
        ui.window().set_size(slint::LogicalSize::new(1170., 760.));
        ui.set_connected(true);
        store.set_page(AppPage::Settings);
        store.set_settings_section(SettingsSection::Alerts);
        let base = Settings {
            theme: Some(AppTheme::Default),
            playback_volume: Some(33),
            ..Default::default()
        };
        app.borrow_mut().settings = Some(base.clone());
        app.borrow().sync_pending_settings(&ui);
        ui.show()?;
        ui.window().take_snapshot()?;
        let position = slint::LogicalPosition::new(432., 192.);
        let button = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        assert_eq!(theme.get_canvas(), slint::Color::from_rgb_u8(29, 26, 24));
        for key in [Key::Tab, Key::Return] {
            let text: slint::SharedString = key.into();
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        }
        assert_eq!(theme.get_canvas(), slint::Color::from_rgb_u8(0, 0, 0));
        assert_eq!(theme.get_player(), theme.get_canvas());
        assert_eq!(theme.get_player_controls(), theme.get_canvas());
        assert_eq!(theme.get_trim(), theme.get_muted());
        theme.set_system_background(slint::Color::from_rgb_u8(255, 255, 255));
        theme.set_high_contrast(true);
        assert_eq!(theme.get_canvas(), slint::Color::from_rgb_u8(255, 255, 255));
        assert_eq!(theme.get_player(), theme.get_system_background());
        assert_eq!(theme.get_player_controls(), theme.get_system_background());
        assert_eq!(theme.get_trim(), theme.get_text());
        theme.set_high_contrast(false);
        assert_eq!(theme.get_canvas(), slint::Color::from_rgb_u8(0, 0, 0));

        for expected in [AppTheme::OhneB, AppTheme::Oled] {
            let Job::Settings(edit) = jobs.try_recv()? else {
                anyhow::bail!("Expected a settings edit")
            };
            let mut current = base.clone();
            current.playback_volume = Some(75);
            settings::apply_edit(&mut current, &edit.0, edit.1);
            assert_eq!(current.theme, Some(expected));
            assert_eq!(current.playback_volume, Some(75));
        }
        let mut app = app.borrow_mut();
        app.settings.as_mut().unwrap().theme = Some(AppTheme::OhneB);
        app.settings_result(&ui, Ok(()));
        assert_eq!(theme.get_selected(), 2);
        app.settings_result(&ui, Err("Write failed".into()));
        assert_eq!(theme.get_selected(), 1);
        assert_eq!(ui.get_message(), "Write failed");
        Ok(())
    }

    #[test]
    fn trash_retention_settings() -> anyhow::Result<()> {
        use super::{Job, settings};
        use crate::{AppPage, SettingsSection, Store, app};
        use clipp_protocol::Settings;
        use slint::ComponentHandle;
        use std::sync::mpsc;
        let ui = crate::test_dashboard()?;
        let (tx, jobs) = mpsc::sync_channel(4);
        let state = app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
        let store = ui.global::<Store>();
        ui.window().set_size(slint::LogicalSize::new(1170., 800.));
        ui.set_connected(true);
        ui.set_capture_source("Display 1".into());
        store.set_page(AppPage::Settings);
        store.set_settings_section(SettingsSection::Storage);
        store.set_has_presets(true);
        store.set_library_path("Example library".into());
        let base = Settings {
            preferences: Some(Default::default()),
            trash_retention_days: Some(30),
            ..Default::default()
        };
        state.borrow_mut().settings = Some(base.clone());
        settings::populate(&ui, &base, &mut state.borrow_mut().sources);
        ui.show()?;
        let image = ui.window().take_snapshot()?;
        if let Some(path) = std::env::var_os("CLIPP_TEST_STORAGE_PNG") {
            image::save_buffer(
                path,
                image.as_bytes(),
                image.width(),
                image.height(),
                image::ColorType::Rgba8,
            )?;
        }
        assert_eq!(store.get_retention_index(), 3);
        for (index, days) in [0, 7, 14, 30].into_iter().enumerate() {
            store.set_retention_index(index as i32);
            store.invoke_save_settings();
            let Job::Settings(edit) = jobs.try_recv()? else {
                anyhow::bail!("Expected a retention edit")
            };
            let mut current = base.clone();
            current.replay_enabled = true;
            settings::apply_edit(&mut current, &edit.0, edit.1);
            assert!(current.replay_enabled);
            assert_eq!(current.trash_retention_days, Some(days));
        }
        let mut legacy = base;
        legacy.trash_retention_days = None;
        settings::populate(&ui, &legacy, &mut state.borrow_mut().sources);
        assert_eq!(store.get_retention_index(), -1);
        Ok(())
    }
}
