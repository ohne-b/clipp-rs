use super::{App, SETTINGS};
use crate::{
    Dashboard,
    features::library,
    platform::client::{Browse, Job, Page},
};
use clipp_protocol::Command;
use slint::{ComponentHandle, Model, ModelRc, SharedString, TimerMode, VecModel};
use std::time::Duration;

impl App {
    pub(super) fn search_changed(&mut self, ui: &Dashboard) {
        self.requested_clip = None;
        self.pending_clip = None;
        let weak = ui.as_weak();
        self.search_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(180),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_browse_current();
                }
            },
        );
    }

    pub(super) fn update_library(&mut self, ui: &Dashboard, browse: Browse, page: Page) {
        if self.browse == browse {
            self.stop_preview(ui);
            self.browse.number = page.number;
            self.remember_browse();
            self.page = page;
            ui.set_library_filtered(
                !self.browse.query.is_empty()
                    || self.browse.kind_index != 0
                    || !self.browse.game.is_empty(),
            );
            self.show_game_filter(ui);
            ui.set_library_ready(true);
            library::render_page(ui, &self.page, self.browse.view);
        }
    }

    pub(super) fn browse_current(&mut self, ui: &Dashboard, number: u32) {
        self.search_timer.stop();
        let view = ui.get_page();
        if view == SETTINGS {
            return;
        }
        let input = ui.get_search();
        let query = input.trim();
        let store = ui.global::<crate::Store>();
        let index = store.get_game_index();
        let browse = Browse {
            view,
            number,
            kind_index: ui.get_kind_index(),
            query: query[..query.floor_char_boundary(256)].to_owned(),
            game: if index > 0 {
                store
                    .get_game_options()
                    .row_data(index as usize)
                    .unwrap_or_default()
                    .to_string()
            } else {
                String::new()
            },
            oldest_first: ui.get_sort_index() == 1,
            largest_first: ui.get_sort_index() == 2,
        };
        if self.browse != browse {
            self.requested_clip = None;
            self.pending_clip = None;
        }
        if self.load_browse(ui, browse) {
            self.remember_browse();
        } else {
            self.show_browse(ui);
        }
    }

    pub(super) fn load_browse(&mut self, ui: &Dashboard, browse: Browse) -> bool {
        if self.browse == browse {
            return true;
        }
        if ui.get_connected() && !self.send(ui, Job::Browse(browse.clone())) {
            return false;
        }
        self.browse = browse;
        self.page = Page::default();
        ui.set_library_ready(false);
        library::render_page(ui, &self.page, self.browse.view);
        true
    }

    pub(super) fn show_browse(&self, ui: &Dashboard) {
        ui.set_page(self.browse.view);
        ui.set_search(self.browse.query.as_str().into());
        ui.set_sort_index(if self.browse.largest_first {
            2
        } else {
            i32::from(self.browse.oldest_first)
        });
        ui.set_kind_index(self.browse.kind_index);
        self.show_game_filter(ui);
    }

    fn show_game_filter(&self, ui: &Dashboard) {
        let mut options = vec![SharedString::from("All games")];
        options.extend(self.page.games.iter().map(SharedString::from));
        let index = if self.browse.game.is_empty() {
            0
        } else {
            options
                .iter()
                .skip(1)
                .position(|name| name.as_str() == self.browse.game)
                .map(|i| i + 1)
                .unwrap_or_else(|| {
                    options.push(self.browse.game.as_str().into());
                    options.len() - 1
                })
        };
        let store = ui.global::<crate::Store>();
        store.set_game_options(ModelRc::new(VecModel::from(options)));
        store.set_game_index(index as i32);
        store.set_filtered_game_icon(
            self.page
                .clips
                .iter()
                .find(|c| c.game.as_deref() == Some(&self.browse.game))
                .and_then(|c| c.game_icon.as_deref())
                .and_then(|p| slint::Image::load_from_path(p).ok())
                .unwrap_or_default(),
        );
    }

    pub(super) fn change_page(&mut self, ui: &Dashboard, next: bool) {
        let page = &self.page;
        let number = if next {
            if !page.has_next {
                return;
            }
            page.number + 1
        } else {
            let Some(number) = page.number.checked_sub(1) else {
                return;
            };
            number
        };
        self.browse_current(ui, number);
    }

    pub(super) fn set_trashed(&mut self, ui: &Dashboard, trashed: bool) {
        let Some(id) = self.selected.as_ref().map(|clip| clip.id.clone()) else {
            return;
        };
        self.close_clip(ui);
        let command = if trashed {
            Command::Trash { id }
        } else {
            Command::Restore { id }
        };
        self.request(ui, command, "", "Updating library…");
    }
}
