use super::{App, SETTINGS};
use crate::{
    Dashboard,
    features::library,
    platform::client::{Browse, Job, Page},
};
use clipp_protocol::Command;
use slint::{ComponentHandle, TimerMode};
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
            ui.set_library_filtered(!self.browse.query.is_empty() || self.browse.kind_index != 0);
            ui.set_library_ready(true);
            library::render_page(ui, &self.page);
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
        let browse = Browse {
            view,
            number,
            kind_index: ui.get_kind_index(),
            query: query[..query.floor_char_boundary(256)].to_owned(),
            game: self.browse.game.clone(),
            oldest_first: ui.get_sort_index() == 1,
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
        library::render_page(ui, &self.page);
        true
    }

    pub(super) fn show_browse(&self, ui: &Dashboard) {
        ui.set_page(self.browse.view);
        ui.set_search(self.browse.query.as_str().into());
        ui.set_sort_index(i32::from(self.browse.oldest_first));
        ui.set_kind_index(self.browse.kind_index);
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
