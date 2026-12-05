use super::{App, message};
use crate::{
    Dashboard, Shortcuts,
    features::settings,
    platform::client::{Browse, Job},
};
use clipp_protocol::{Command, Sources, Status};
use slint::ComponentHandle;

impl App {
    pub(super) fn toggle_buffer(&self, ui: &Dashboard) {
        if let Some(mut settings) = self.settings.clone() {
            settings.replay_enabled = !settings.replay_enabled;
            self.request(
                ui,
                Command::Configure {
                    settings: Box::new(settings),
                },
                "",
                "Changing replay buffer…",
            );
        }
    }

    pub(super) fn save_clip(&self, ui: &Dashboard) {
        if let Some(settings) = &self.settings {
            self.request(
                ui,
                Command::Save {
                    seconds: settings.replay_seconds,
                },
                "Replay requested",
                "Saving replay…",
            );
        }
    }

    pub(super) fn toggle_session(&self, ui: &Dashboard) {
        let (command, message) = if ui.get_session_active() {
            (Command::StopSession, "Finishing recording…")
        } else {
            (Command::StartSession, "Starting recording…")
        };
        self.request(ui, command, "", message);
    }

    pub(super) fn update_status(&mut self, ui: &Dashboard, status: Status) {
        let fresh = !ui.get_connected();
        let active = status.capture["active"].as_bool().unwrap_or(false);
        let game = status.capture["game"].as_str().unwrap_or_default();
        let store = ui.global::<crate::Store>();
        store.set_library_path(
            status.capture["library_folder"]
                .as_str()
                .unwrap_or_default()
                .into(),
        );
        let used = status.capture["library_bytes"].as_u64();
        let free = status.capture["available_bytes"].as_u64();
        let size_label = |bytes: Option<u64>, suffix: &str| match bytes {
            None => String::new(),
            Some(0) => format!("0 B {suffix}"),
            Some(n) => format!("{} {suffix}", crate::features::library::file_size(n)),
        };
        store.set_storage_used(size_label(used, "used").into());
        store.set_storage_free(size_label(free, "free").into());
        store.set_storage_fraction(used.zip(free).map_or(-1.0, |(used, free)| {
            (used as f64 / (used as f64 + free as f64).max(1.0)) as f32
        }));
        let warning = if status.capture["storage_disconnected"].as_bool() == Some(true) {
            "Recording folder disconnected. Reconnect it or choose another folder."
        } else if free.is_some_and(|n| n < 512 << 20) {
            "Recording drive is low on space."
        } else {
            ""
        };
        let warn_now = !warning.is_empty() && store.get_storage_warning() != warning;
        store.set_storage_warning(warning.into());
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
        let recording = status.capture["recording"].as_bool().unwrap_or(false);
        let replay = status.settings.replay_enabled;
        ui.set_connecting(false);
        ui.set_connected(true);
        ui.set_session_active(recording);
        ui.set_buffer_active(replay);
        ui.set_can_save(active && (replay || recording));
        let title = if recording {
            "Recording session"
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
        if fresh {
            message(ui, "");
            if self.browse != Browse::default() {
                self.send(ui, Job::Browse(self.browse.clone()));
            }
            if let Some(id) = self.pending_clip.take() {
                self.open(ui, &id);
            }
        }
        if !status.last_event.is_empty()
            && status.last_event != "Ready"
            && status.last_event != self.last_event
        {
            message(ui, status.last_event.as_str());
        }
        if warn_now {
            message(ui, warning);
        }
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
            settings::populate(ui, current, &mut self.sources);
        }
    }

    pub(super) fn update_sources(&mut self, ui: &Dashboard, sources: Sources) {
        if let Some(settings) = &self.settings {
            settings::update_sources(ui, settings, &mut self.sources, sources);
        }
    }

    pub(super) fn save_settings(&self, ui: &Dashboard) {
        let Some(settings) = self.settings.clone() else {
            return;
        };
        let settings = settings::read(ui, settings, &self.sources);
        if let Err(error) = settings.validate() {
            message(ui, error.to_string());
        } else {
            self.request(
                ui,
                Command::Configure {
                    settings: Box::new(settings),
                },
                "Settings saved",
                "Saving settings…",
            );
        }
    }

    pub(super) fn save_shortcuts(&self, ui: &Dashboard) {
        if ui.get_connected() && !ui.get_shortcuts_pending() {
            ui.set_shortcuts_pending(self.send(ui, Job::SaveShortcuts(ui.get_shortcut_draft())));
        }
    }
}
