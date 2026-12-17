use super::App;
use crate::{Dashboard, features::library::timestamp, platform::player::Player};
use anyhow::Result;
use slint::{ComponentHandle, TimerMode};
use std::time::Duration;

#[cfg(test)]
mod tests;

impl App {
    pub(super) fn start_player(
        &mut self,
        ui: &Dashboard,
        start: Option<crate::platform::preview::PreviewPosition>,
    ) {
        self.clear_player(ui);
        let Some(clip) = &self.selected else { return };
        if clip.kind == "screenshot" {
            return;
        }
        let muted = ui.global::<crate::Store>().get_start_clips_muted()
            || start.is_some_and(|position| position.muted);
        let progress = start.map(|position| position.progress);
        let volume = ui.global::<crate::Store>().get_playback_volume() as u8;
        match Player::open(ui, &clip.path, &mut self.media, progress, muted, volume) {
            Ok(player) => {
                self.player = Some(player);
                ui.set_muted(muted);
            }
            Err(error) => {
                ui.set_playback_error(format!("{error:#}").into());
                return;
            }
        }
        self.player_interval(ui, 125);
    }

    pub(super) fn player_interval(&self, ui: &Dashboard, millis: u64) {
        let weak = ui.as_weak();
        self.player_timer.start(
            TimerMode::Repeated,
            Duration::from_millis(millis),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_dispatch();
                }
            },
        );
    }

    pub(super) fn stop_player(&mut self, ui: &Dashboard) {
        crate::platform::frame::leave_player_fullscreen(ui);
        self.selected = None;
        ui.set_player_open(false);
        self.clear_player(ui);
        let store = ui.global::<crate::Store>();
        self.details.cancel();
        store.set_loading_image(false);
        store.set_selected_image(Default::default());
        store.set_selected_clip(Default::default());
    }

    fn clear_player(&mut self, ui: &Dashboard) {
        self.close_editor(ui);
        if self.player.is_some() {
            self.save_playback_volume(ui);
        }
        self.player_timer.stop();
        ui.global::<crate::Store>().set_playback_rate(1.0);
        if let Some(player) = self.player.take() {
            player.hide(ui);
        }
        ui.set_playback_ready(false);
        ui.global::<crate::Store>().set_playback_has_audio(false);
        ui.set_playback_error("".into());
        ui.set_playing(false);
        ui.set_muted(false);
        ui.set_play_position(0.0);
        let seconds = self
            .selected
            .as_ref()
            .map_or(0, |clip| clip.duration_ms / 1000);
        ui.set_time_label(format!("0:00 / {}", timestamp(seconds)).into());
    }

    fn fail_player(&mut self, ui: &Dashboard, error: anyhow::Error) {
        self.clear_player(ui);
        ui.set_playback_error(format!("{error:#}").into());
    }

    pub(super) fn with_player(
        &mut self,
        ui: &Dashboard,
        action: impl FnOnce(&Player) -> Result<()>,
    ) {
        if ui.get_playback_ready()
            && let Some(player) = &self.player
            && let Err(error) = action(player)
        {
            self.fail_player(ui, error);
        }
    }

    pub(super) fn change_playback_volume(&mut self, ui: &Dashboard, volume: i32) {
        let volume = volume.clamp(0, 100) as u8;
        let store = ui.global::<crate::Store>();
        self.with_player(ui, |player| {
            if store.get_playback_volume() != i32::from(volume) {
                player.set_volume(volume)?;
            }
            if volume > 0 && ui.get_muted() {
                player.set_muted(false)?;
                ui.set_muted(false);
            }
            store.set_playback_volume(i32::from(volume));
            Ok(())
        });
        if volume > 0 && store.get_playback_volume() == i32::from(volume) {
            self.last_audible_volume = volume;
        }
    }

    pub(super) fn save_playback_volume(&mut self, ui: &Dashboard) {
        if let Some(base) = self.submitted_settings.as_ref().or(self.settings.as_ref())
            && base.playback_volume.is_some()
        {
            let mut next = base.clone();
            next.playback_volume = Some(ui.global::<crate::Store>().get_playback_volume() as u8);
            self.submit_settings(ui, next);
        }
    }

    pub(super) fn toggle_playback_mute(&mut self, ui: &Dashboard) {
        if ui.global::<crate::Store>().get_playback_volume() == 0 {
            self.change_playback_volume(ui, i32::from(self.last_audible_volume));
            self.save_playback_volume(ui);
            return;
        }
        self.with_player(ui, |player| {
            let muted = !ui.get_muted();
            player.set_muted(muted)?;
            ui.set_muted(muted);
            Ok(())
        });
    }

    pub(super) fn jump_mark(&mut self, ui: &Dashboard) {
        if let Some(&milliseconds) = self
            .selected
            .as_ref()
            .and_then(|clip| clip.bookmarks_ms.get(ui.get_mark_index() as usize))
        {
            self.with_player(ui, |player| {
                player.seek_seconds(milliseconds as f64 / 1000.0)
            });
        }
    }

    pub(super) fn tick_player(&mut self, ui: &Dashboard) {
        self.tick_editor(ui);
        if let Some(player) = &mut self.player
            && let Err(error) = player.tick(ui)
        {
            self.fail_player(ui, error);
        }
    }
}
