use super::{App, message};
use crate::{
    Dashboard,
    features::settings,
    platform::client::{Browse, Job},
};
use clipp_protocol::{Command, Sources, Status};

impl App {
    pub(super) fn toggle_buffer(&self, ui: &Dashboard) {
        if let Some(mut settings) = self.settings.clone() {
            settings.replay_enabled = !settings.replay_enabled;
            self.request(
                ui,
                Command::Configure { settings },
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
        let recording = status.capture["recording"].as_bool().unwrap_or(false);
        let replay = status.settings.replay_enabled;
        ui.set_connecting(false);
        ui.set_connected(true);
        ui.set_session_active(recording);
        ui.set_buffer_active(replay);
        ui.set_can_save(active && replay);
        let title = if recording {
            "Recording session"
        } else if active && replay {
            "Replay buffer active"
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
        self.last_event = status.last_event;
        self.show_update(ui, status.update, fresh);

        let refresh_settings = fresh
            || self.settings.as_ref().is_none_or(|old| {
                let mut previous = old.clone();
                previous.replay_enabled = replay;
                previous != status.settings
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
                Command::Configure { settings },
                "Settings saved",
                "Saving settings…",
            );
        }
    }
}
