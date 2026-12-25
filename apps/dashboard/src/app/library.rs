use super::App;
use crate::{
    AppPage, Dashboard,
    features::library,
    platform::client::{Browse, Job, Page},
};
use clipp_protocol::{Command, TrashAction};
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

    pub(super) fn favorite(&mut self, ui: &Dashboard, id: String, enabled: bool) {
        if !self.send(ui, Job::Favorite(id.clone(), enabled)) {
            return;
        }
        let pending = self.pending_favorites.entry(id.clone()).or_default();
        pending.0 += 1;
        pending.1 = enabled;
        if let Some(clip) = self.page.clips.iter_mut().find(|c| c.id == id) {
            clip.favorite = enabled;
        }
        if self.browse.view == AppPage::Favorites && !enabled {
            self.page.clips.retain(|c| c.id != id);
            library::render_page(ui, &self.page, self.browse.view, &mut self.thumbnails);
        } else {
            for group in ui.get_clip_groups().iter() {
                if let Some((index, mut card)) =
                    group.cards.iter().enumerate().find(|(_, c)| c.id == id)
                {
                    card.favorite = enabled;
                    group.cards.set_row_data(index, card);
                    break;
                }
            }
        }
    }

    pub(super) fn update_library(&mut self, ui: &Dashboard, browse: Browse, mut page: Page) {
        if self.browse == browse {
            for action in &self.pending_trash {
                hide_pending(&mut page, action, browse.view);
            }
            for clip in &mut page.clips {
                if let Some((_, enabled)) = self.pending_favorites.get(&clip.id) {
                    clip.favorite = *enabled;
                }
            }
            if browse.view == AppPage::Favorites {
                page.clips.retain(|clip| clip.favorite);
            }
            let changed = self.page.clips != page.clips
                || self.page.catalog != page.catalog
                || self.page.number != page.number
                || self.page.has_next != page.has_next;
            if changed {
                let store = ui.global::<crate::Store>();
                let remaining: Vec<_> = store
                    .get_selected_ids()
                    .iter()
                    .filter(|id| page.clips.iter().any(|clip| *id == clip.id))
                    .collect();
                store.set_selected_ids(ModelRc::new(VecModel::from(remaining)));
                self.stop_preview(ui);
            }
            self.browse.number = page.number;
            self.remember_browse();
            self.page = page;
            ui.set_library_filtered(
                !self.browse.query.is_empty()
                    || self.browse.kind_index != 0
                    || !self.browse.games.is_empty(),
            );
            self.show_game_filter(ui);
            ui.set_library_ready(true);
            if changed {
                library::render_page(ui, &self.page, self.browse.view, &mut self.thumbnails);
            }
        }
    }

    pub(super) fn browse_current(&mut self, ui: &Dashboard, number: u32) {
        self.search_timer.stop();
        let view = ui.get_page();
        if view == AppPage::Settings {
            return;
        }
        let input = ui.get_search();
        let query = input.trim();
        let store = ui.global::<crate::Store>();
        let browse = Browse {
            view,
            number,
            kind_index: ui.get_kind_index(),
            query: query[..query.floor_char_boundary(256)].to_owned(),
            games: store
                .get_selected_games()
                .iter()
                .map(|name| name.to_string())
                .collect(),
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
        ui.global::<crate::Store>()
            .set_selected_ids(Default::default());
        self.browse = browse;
        ui.set_library_ready(false);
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
        let mut options: Vec<_> = self.page.games.iter().map(SharedString::from).collect();
        let selected: Vec<_> = self.browse.games.iter().map(SharedString::from).collect();
        for game in &selected {
            if !options.contains(game) {
                options.push(game.clone());
            }
        }
        let store = ui.global::<crate::Store>();
        if !store.get_game_options().iter().eq(options.iter().cloned()) {
            store.set_game_options(ModelRc::new(VecModel::from(options)));
        }
        if !store
            .get_selected_games()
            .iter()
            .eq(selected.iter().cloned())
        {
            store.set_selected_games(ModelRc::new(VecModel::from(selected)));
        }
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

    pub(super) fn selection(&self, ui: &Dashboard) -> Vec<String> {
        let selected = ui.global::<crate::Store>().get_selected_ids();
        self.page
            .clips
            .iter()
            .filter(|clip| selected.iter().any(|id| id == clip.id))
            .map(|clip| clip.id.clone())
            .collect()
    }

    pub(super) fn apply_trash(&mut self, ui: &Dashboard, action: TrashAction) {
        self.stop_preview(ui);
        if !self.send(
            ui,
            Job::Request(Command::TrashBatch {
                action: action.clone(),
            }),
        ) {
            return;
        }
        ui.global::<crate::Store>()
            .set_selected_ids(Default::default());
        hide_pending(&mut self.page, &action, self.browse.view);
        self.pending_trash.push_back(action);
        library::render_page(ui, &self.page, self.browse.view, &mut self.thumbnails);
    }

    pub(super) fn set_trashed(&mut self, ui: &Dashboard, trashed: bool) {
        let Some(id) = self.selected.as_ref().map(|clip| clip.id.clone()) else {
            return;
        };
        self.close_clip(ui);
        self.apply_trash(
            ui,
            if trashed {
                TrashAction::Move(vec![id])
            } else {
                TrashAction::Restore(vec![id])
            },
        );
    }
}

fn hide_pending(page: &mut Page, action: &TrashAction, view: AppPage) {
    match action {
        TrashAction::Move(ids) if view != AppPage::Trash => {
            page.clips.retain(|c| !ids.contains(&c.id))
        }
        TrashAction::Restore(ids) | TrashAction::Delete(ids) if view == AppPage::Trash => {
            page.clips.retain(|c| !ids.contains(&c.id))
        }
        TrashAction::Empty if view == AppPage::Trash => {
            page.clips.clear();
            page.has_next = false;
        }
        _ => {}
    }
}

// Preserve the top row's first clip and fractional offset across column changes.
// Day headers do not scale with the thumbnail height.
pub(super) fn grid_offset(
    groups: ModelRc<crate::ClipGroup>,
    offset: f32,
    height: f32,
    old_cols: i32,
    old_step: f32,
    cols: i32,
    step: f32,
) -> f32 {
    let mut before = 0.;
    let mut after = 0.;
    let mut anchor = None;
    for group in groups.iter() {
        let header = if group.heading.is_empty() { 0. } else { 26. };
        let count = group.cards.row_count();
        let bottom = before + header + count.div_ceil(old_cols as usize) as f32 * old_step;
        if anchor.is_none() && offset < bottom {
            let row = (offset - before - header) / old_step;
            anchor = Some(if row < 0. {
                after + (offset - before)
            } else {
                let first = row.floor() as usize * old_cols as usize;
                after + header + ((first / cols as usize) as f32 + row.fract()) * step
            });
        }
        before = bottom;
        after += header + count.div_ceil(cols as usize) as f32 * step;
    }
    anchor.unwrap_or(after).clamp(0., (after - height).max(0.))
}

#[test]
fn grid_anchor_preserves_group_row_and_clamps_the_last_page() {
    let group = |n| crate::ClipGroup {
        heading: "Today".into(),
        cards: ModelRc::new(VecModel::from(vec![crate::ClipCard::default(); n])),
    };
    let groups = ModelRc::new(VecModel::from(vec![group(4), group(12)]));
    let offset = |y| grid_offset(groups.clone(), y, 300., 2, 400., 3, 260.);
    assert_eq!(offset(836.), 556.);
    assert_eq!(offset(1852.), 962.);
    assert_eq!(offset(3100.), 1312.);
}

#[test]
fn library_releases_distant_and_hidden_cards() -> anyhow::Result<()> {
    use std::sync::mpsc;
    let ui = crate::test_dashboard()?;
    let _app = super::bind_dashboard(&ui, None, mpsc::sync_channel(1).0, mpsc::channel().1);
    ui.window().set_size(slint::LogicalSize::new(1170., 800.));
    let cards = ModelRc::new(VecModel::from(vec![
        crate::ClipCard {
            has_thumbnail: true,
            ..Default::default()
        };
        24
    ]));
    ui.set_clip_groups(ModelRc::new(VecModel::from(vec![crate::ClipGroup {
        heading: "Today".into(),
        cards: cards.clone(),
    }])));
    ui.set_library_ready(true);
    ui.show()?;
    let draw = || -> anyhow::Result<()> {
        ui.window().take_snapshot()?;
        slint::platform::update_timers_and_animations();
        Ok(())
    };
    draw()?;
    draw()?;
    assert!(cards.row_data(0).unwrap().has_thumbnail);
    assert!(!cards.row_data(23).unwrap().has_thumbnail);
    ui.set_player_open(true);
    draw()?;
    assert!(cards.iter().all(|card| !card.has_thumbnail));
    Ok(())
}

#[test]
fn trash_actions() -> anyhow::Result<()> {
    use std::sync::mpsc;
    let ui = crate::test_dashboard()?;
    let (tx, jobs) = mpsc::sync_channel(4);
    let (updates, rx) = mpsc::channel();
    let app = super::bind_dashboard(&ui, None, tx, rx);
    ui.window().set_size(slint::LogicalSize::new(1186., 800.));
    ui.set_connected(true);
    ui.set_capture_source("Display 1".into());
    let browse = Browse {
        view: AppPage::Trash,
        ..Default::default()
    };
    app.borrow_mut().browse = browse.clone();
    app.borrow().show_browse(&ui);
    let page = || Page {
        clips: ["Final round", "Overtime", "Match highlights"]
            .map(|title| clipp_protocol::Clip {
                title: title.into(),
                id: title.into(),
                path: Default::default(),
                kind: "clip".into(),
                duration_ms: 30000,
                created_ms: 1797850000000,
                bytes: 16777216,
                trashed: true,
                favorite: false,
                thumbnail: None,
                game: None,
                game_icon: None,
                bookmarks_ms: vec![],
            })
            .into(),
        ..Default::default()
    };
    app.borrow_mut().update_library(&ui, browse.clone(), page());
    ui.show()?;
    let snapshot = |name: &str| -> anyhow::Result<()> {
        let frame = ui.window().take_snapshot()?;
        if let Some(dir) = std::env::var_os("CLIPP_TEST_TRASH_PNG") {
            image::save_buffer(
                std::path::PathBuf::from(dir).join(format!("{name}.png")),
                frame.as_bytes(),
                frame.width(),
                frame.height(),
                image::ColorType::Rgba8,
            )?;
        }
        Ok(())
    };
    snapshot("trash")?;
    let store = ui.global::<crate::Store>();
    use slint::platform::{PointerEventButton, WindowEvent};
    let click = |x, y| {
        let position = slint::LogicalPosition::new(x, y);
        let button = PointerEventButton::Left;
        ui.window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        ui.window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        ui.window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
    };
    click(280., 146.);
    click(900., 250.);
    assert_eq!(store.get_selected_ids().row_count(), 2);
    snapshot("selection")?;
    store.invoke_trash_selection();
    assert!(
        matches!(jobs.try_recv()?, Job::Request(Command::TrashBatch {action: TrashAction::Restore(ids)}) if ids == ["Final round","Overtime"])
    );
    assert_eq!(store.get_selected_ids().row_count(), 0);
    let count = || {
        ui.get_clip_groups()
            .iter()
            .map(|g| g.cards.row_count())
            .sum::<usize>()
    };
    assert_eq!(count(), 1);
    // A stale read cannot resurrect the cards. A rejected operation must.
    app.borrow_mut().update_library(&ui, browse.clone(), page());
    assert_eq!(count(), 1);
    updates
        .send(crate::platform::client::Update::TrashSettled(1))
        .unwrap();
    ui.invoke_dispatch();
    app.borrow_mut().update_library(&ui, browse, page());
    assert_eq!(count(), 3);
    app.borrow_mut().apply_trash(&ui, TrashAction::Empty);
    assert_eq!(count(), 0);
    // Moving a single card also takes effect before the engine responds.
    let mut live = page();
    for clip in &mut live.clips {
        clip.trashed = false;
    }
    app.borrow_mut().browse = Browse::default();
    app.borrow_mut()
        .update_library(&ui, Browse::default(), live);
    store.invoke_trash_card("Overtime".into());
    assert_eq!(count(), 2);
    drop(jobs);
    store.invoke_trash_card("Final round".into());
    assert_eq!(count(), 2);
    Ok(())
}
