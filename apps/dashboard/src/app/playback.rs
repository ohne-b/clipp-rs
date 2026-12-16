use super::App;
use crate::{Dashboard, features::library::timestamp, platform::player::Player};
use anyhow::Result;
use slint::{ComponentHandle, TimerMode};
use std::time::Duration;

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
        match Player::open(ui, &clip.path, &mut self.media, progress, muted) {
            Ok(player) => {
                self.player = Some(player);
                ui.set_muted(muted);
            }
            Err(error) => {
                ui.set_playback_error(format!("{error:#}").into());
                return;
            }
        }
        let weak = ui.as_weak();
        self.player_timer
            .start(TimerMode::Repeated, Duration::from_millis(125), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_dispatch();
                }
            });
    }

    pub(super) fn stop_player(&mut self, ui: &Dashboard) {
        crate::platform::frame::leave_player_fullscreen(ui);
        self.selected = None;
        ui.set_player_open(false);
        self.clear_player(ui);
        let store = ui.global::<crate::Store>();
        store.set_selected_image(Default::default());
        store.set_selected_clip(Default::default());
    }

    fn clear_player(&mut self, ui: &Dashboard) {
        self.player_timer.stop();
        ui.global::<crate::Store>().set_playback_rate(1.0);
        if let Some(player) = self.player.take() {
            player.hide(ui);
        }
        ui.set_playback_ready(false);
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
        if let Some(player) = &mut self.player
            && let Err(error) = player.tick(ui)
        {
            self.fail_player(ui, error);
        }
    }
}
