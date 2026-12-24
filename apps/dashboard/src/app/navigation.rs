use super::{App, message};
use crate::{
    AppPage, Dashboard, SettingsSection,
    features::library,
    platform::client::{Browse, Job},
};
use crate::{Store, platform::preview::PreviewPosition};
use clipp_protocol::Clip;
use slint::ComponentHandle;

const HISTORY_LIMIT: usize = 32;

#[derive(Clone, PartialEq)]
enum Route {
    Browse(Browse),
    Settings(SettingsSection),
    Clip { id: String, browse: Browse },
}

pub(super) struct History {
    entries: Vec<Route>,
    index: usize,
}

impl History {
    pub(super) fn new() -> Self {
        Self {
            entries: vec![Route::Browse(Browse::default())],
            index: 0,
        }
    }

    fn neighbor(&self, forward: bool) -> Option<usize> {
        if forward {
            (self.index + 1 < self.entries.len()).then_some(self.index + 1)
        } else {
            self.index.checked_sub(1)
        }
    }

    fn commit(&mut self, route: Route, existing: Option<usize>) {
        if let Some(index) = existing {
            self.entries[index] = route;
            self.index = index;
        } else if route != self.entries[self.index] {
            self.entries.truncate(self.index + 1);
            self.entries.push(route);
            if self.entries.len() > HISTORY_LIMIT {
                self.entries.remove(0);
            }
            self.index = self.entries.len() - 1;
        }
    }

    fn forget_clip(&mut self, id: &str) -> bool {
        let mut current_removed = false;
        for index in (0..self.entries.len()).rev() {
            if let Route::Clip {
                id: clip_id,
                browse,
            } = &self.entries[index]
                && clip_id == id
            {
                if index == self.index {
                    self.entries[index] = Route::Browse(browse.clone());
                    current_removed = true;
                } else {
                    self.entries.remove(index);
                    if index < self.index {
                        self.index -= 1;
                    }
                }
            }
        }
        current_removed
    }
}

struct FullscreenStart {
    position: PreviewPosition,
    frame: Option<slint::Image>,
}

pub(super) struct DetailRequest {
    fullscreen: Option<FullscreenStart>,
    id: String,
    token: u64,
    browse: Browse,
    history_index: Option<usize>,
}

impl App {
    pub(super) fn navigate(&mut self, ui: &Dashboard, view: AppPage) {
        let route = if view == AppPage::Settings {
            Route::Settings(ui.get_settings_section())
        } else {
            Route::Browse(Browse {
                view,
                oldest_first: ui.get_sort_index() == 1,
                largest_first: ui.get_sort_index() == 2,
                ..Browse::default()
            })
        };
        self.select_route(ui, route, None);
    }

    pub(super) fn open_game(&mut self, ui: &Dashboard, game: String) {
        self.select_route(
            ui,
            Route::Browse(Browse {
                games: vec![game],
                ..Default::default()
            }),
            None,
        );
    }

    pub(super) fn history_step(&mut self, ui: &Dashboard, forward: bool) {
        if let Some(index) = self.history.neighbor(forward) {
            self.select_route(ui, self.history.entries[index].clone(), Some(index));
        }
    }

    fn begin_navigation(&mut self, ui: &Dashboard) {
        self.submit_preset(ui, false, false);
        self.stop_preview(ui);
        self.search_timer.stop();
        self.pending_clip = None;
        self.requested_clip = None;
    }

    fn select_route(&mut self, ui: &Dashboard, route: Route, history_index: Option<usize>) {
        self.begin_navigation(ui);
        match &route {
            Route::Browse(browse) => {
                if !self.load_browse(ui, browse.clone()) {
                    return;
                }
                self.stop_player(ui);
                self.show_browse(ui);
            }
            Route::Settings(section) => {
                self.stop_player(ui);
                let section = *section;
                ui.set_settings_section(section);
                ui.set_page(AppPage::Settings);
                if ui.get_connected()
                    && matches!(section, SettingsSection::Capture | SettingsSection::Audio)
                {
                    self.refresh_sources(ui, false);
                }
            }
            Route::Clip { id, browse } => {
                self.request_clip(ui, id, browse.clone(), history_index, None);
                return;
            }
        }
        self.commit_route(ui, route, history_index);
    }

    fn commit_route(&mut self, ui: &Dashboard, route: Route, history_index: Option<usize>) {
        self.history.commit(route, history_index);
        self.update_history_buttons(ui);
    }

    fn update_history_buttons(&self, ui: &Dashboard) {
        ui.set_can_go_back(self.history.neighbor(false).is_some());
        ui.set_can_go_forward(self.history.neighbor(true).is_some());
    }

    pub(super) fn remember_browse(&mut self) {
        if let Route::Browse(browse) | Route::Clip { browse, .. } =
            &mut self.history.entries[self.history.index]
        {
            *browse = self.browse.clone();
        }
    }

    pub(super) fn open(&mut self, ui: &Dashboard, id: &str) {
        self.open_card(ui, id, false);
    }

    pub(super) fn open_card(&mut self, ui: &Dashboard, id: &str, fullscreen: bool) {
        let store = ui.global::<Store>();
        let start = fullscreen.then(|| {
            let active = store.get_preview_id() == id;
            FullscreenStart {
                position: PreviewPosition {
                    progress: if active {
                        store.get_preview_progress()
                    } else {
                        0.
                    },
                    muted: !active || store.get_preview_muted(),
                },
                frame: active
                    .then(|| store.get_preview_frame())
                    .filter(|image| image.size().width > 0),
            }
        });
        self.begin_navigation(ui);
        self.request_clip(ui, id, self.browse.clone(), None, start);
    }

    fn request_clip(
        &mut self,
        ui: &Dashboard,
        id: &str,
        browse: Browse,
        history_index: Option<usize>,
        fullscreen: Option<FullscreenStart>,
    ) {
        if ui.get_connected() {
            self.next_detail = self.next_detail.wrapping_add(1);
            let token = self.next_detail;
            if self.send(
                ui,
                Job::Detail {
                    id: id.into(),
                    token,
                },
            ) {
                self.requested_clip = Some(DetailRequest {
                    fullscreen,
                    id: id.into(),
                    token,
                    browse,
                    history_index,
                });
            }
            return;
        }
        if !ui.get_library_ready() && history_index.is_none() {
            self.pending_clip = Some(id.to_owned());
            return;
        }
        let Some(clip) = self.page.clips.iter().find(|clip| clip.id == id).cloned() else {
            message(ui, "Connect the recorder to open this clip");
            return;
        };
        self.show_clip(ui, clip, browse, history_index, fullscreen);
    }

    pub(super) fn finish_clip_request(
        &mut self,
        ui: &Dashboard,
        token: u64,
        result: Result<Clip, String>,
    ) {
        if self
            .requested_clip
            .as_ref()
            .is_some_and(|request| request.token == token)
        {
            let request = self.requested_clip.take().unwrap();
            match result {
                Ok(clip) => self.show_clip(
                    ui,
                    clip,
                    request.browse,
                    request.history_index,
                    request.fullscreen,
                ),
                Err(error) if error == "Clip was not found" => {
                    let direction = request
                        .history_index
                        .map(|index| index > self.history.index);
                    if self.history.forget_clip(&request.id) {
                        self.stop_player(ui);
                        self.show_browse(ui);
                    }
                    self.update_history_buttons(ui);
                    message(ui, error);
                    if let Some(forward) = direction {
                        self.history_step(ui, forward);
                    }
                }
                Err(error) => message(ui, error),
            }
        }
    }

    fn show_clip(
        &mut self,
        ui: &Dashboard,
        clip: Clip,
        mut browse: Browse,
        history_index: Option<usize>,
        fullscreen: Option<FullscreenStart>,
    ) {
        let page = if clip.trashed {
            AppPage::Trash
        } else if clip.kind == "screenshot" {
            AppPage::Screenshots
        } else if browse.view == AppPage::Sessions && clip.kind == "session" {
            AppPage::Sessions
        } else {
            AppPage::Clips
        };
        if browse.view != page {
            browse = Browse {
                view: page,
                oldest_first: browse.oldest_first,
                largest_first: browse.largest_first,
                ..Browse::default()
            };
        }
        if !self.load_browse(ui, browse.clone()) {
            return;
        }
        crate::platform::frame::leave_player_fullscreen(ui);
        self.show_browse(ui);
        let position = fullscreen.as_ref().map(|start| start.position);
        library::render_details(
            ui,
            &clip,
            fullscreen.and_then(|start| start.frame),
            &mut self.details,
        );
        self.commit_route(
            ui,
            Route::Clip {
                id: clip.id.clone(),
                browse,
            },
            history_index,
        );
        self.selected = Some(clip);
        self.start_player(ui, position);
        if position.is_some() && self.player.is_some() {
            ui.global::<Store>().invoke_toggle_fullscreen();
        }
    }

    pub(super) fn close_clip(&mut self, ui: &Dashboard) {
        let Route::Clip { browse, .. } = &self.history.entries[self.history.index] else {
            self.stop_player(ui);
            return;
        };
        let back = Route::Browse(browse.clone());
        let previous = self
            .history
            .neighbor(false)
            .filter(|&index| self.history.entries[index] == back);
        self.select_route(ui, back, previous);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_preserves_direction_and_replaces_the_forward_path() {
        let mut history = History::new();
        let browse = Browse {
            view: AppPage::Sessions,
            number: 2,
            kind_index: 1,
            query: "test".into(),
            games: vec!["Example".into(), "Second game".into()],
            oldest_first: true,
            largest_first: false,
        };
        let sessions = Route::Browse(browse.clone());
        let clip = Route::Clip {
            id: "session-a".into(),
            browse: browse.clone(),
        };
        history.commit(sessions.clone(), None);
        history.commit(clip.clone(), None);
        history.commit(Route::Settings(SettingsSection::Shortcuts), None);

        let back = history.neighbor(false).unwrap();
        assert!(history.entries[back] == clip);
        history.commit(clip, Some(back));
        let forward = history.neighbor(true).unwrap();
        assert!(history.entries[forward] == Route::Settings(SettingsSection::Shortcuts));
        history.commit(Route::Settings(SettingsSection::Shortcuts), Some(forward));
        assert!(history.neighbor(true).is_none());
        assert!(!history.forget_clip("session-a"));
        let back = history.neighbor(false).unwrap();
        assert!(history.entries[back] == sessions);
        history.commit(sessions, Some(back));
        history.commit(Route::Settings(SettingsSection::Capture), None);
        assert!(history.neighbor(true).is_none());
        assert_eq!(history.entries.len(), 3);

        for id in 0..HISTORY_LIMIT + 5 {
            history.commit(
                Route::Clip {
                    id: id.to_string(),
                    browse: browse.clone(),
                },
                None,
            );
        }
        assert_eq!(history.entries.len(), HISTORY_LIMIT);
        assert_eq!(history.index, HISTORY_LIMIT - 1);
    }
}
