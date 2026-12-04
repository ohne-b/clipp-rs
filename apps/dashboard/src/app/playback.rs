use super::{App, message};
use crate::{Dashboard, platform::player::Player};
use anyhow::Result;
use clipp_protocol::Clip;
use slint::{ComponentHandle, TimerMode};
use std::time::Duration;

impl App {
    pub(super) fn start_player(&mut self, ui: &Dashboard, clip: &Clip) {
        match Player::open(ui, &clip.path) {
            Ok(player) => self.player = Some(player),
            Err(error) => {
                message(ui, format!("Could not start playback. {error}"));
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
        self.selected = None;
        self.clear_player(ui);
        ui.set_player_open(false);
        ui.set_play_position(0.0);
    }

    fn clear_player(&mut self, ui: &Dashboard) {
        self.player_timer.stop();
        drop(self.player.take());
        ui.set_playing(false);
        ui.set_muted(false);
    }

    pub(super) fn with_player(&self, ui: &Dashboard, action: impl FnOnce(&Player) -> Result<()>) {
        if let Some(player) = &self.player
            && let Err(error) = action(player)
        {
            message(ui, error.to_string());
        }
    }

    pub(super) fn jump_mark(&self, ui: &Dashboard) {
        if let Some(milliseconds) = self
            .selected
            .as_ref()
            .and_then(|clip| clip.bookmarks_ms.get(ui.get_mark_index() as usize))
        {
            self.with_player(ui, |player| {
                player.seek_seconds(*milliseconds as f64 / 1000.0)
            });
        }
    }

    pub(super) fn tick_player(&mut self, ui: &Dashboard) {
        if let Some(player) = &mut self.player
            && let Err(error) = player.tick(ui)
        {
            self.clear_player(ui);
            message(ui, error.to_string());
        }
    }
}
