use super::{App, message};
use crate::{
    AppPage, Dashboard,
    features::library::export_name,
    platform::{
        client::{Job, Update},
        dialogs,
    },
};
use clipp_protocol::{Command, TrashAction};
use slint::ComponentHandle;
use std::{cell::RefCell, ffi::OsStr, rc::Rc};

fn export_clip(app: &RefCell<App>, ui: &Dashboard, clip: clipp_protocol::Clip) {
    let screenshot = clip.kind == "screenshot";
    let name = export_name(&clip.title, clip.created_ms, screenshot);
    match dialogs::export_destination(ui, OsStr::new(&name), screenshot) {
        Ok(Some(path)) => app
            .borrow()
            .request(ui, Command::Export { id: clip.id, path }),
        Ok(None) => {}
        Err(error) => message(
            ui,
            format!("Could not choose an export destination. {error}"),
        ),
    }
}

pub(super) fn attach(ui: &Dashboard, app: &Rc<RefCell<App>>) {
    use slint::{Model, ModelRc, VecModel};
    super::presets::attach(ui, app);
    super::editor::attach(ui, app);
    fn add_app(ui: &Dashboard, p: &std::path::Path) {
        let store = ui.global::<crate::Store>();
        let mut apps: Vec<_> = store.get_audio_apps().iter().collect();
        let path = p.to_string_lossy();
        if apps.iter().any(|a| a.path.eq_ignore_ascii_case(&path)) {
            message(ui, "This application is already in the audio mix.");
            return;
        }
        if apps.len() >= 8 {
            message(ui, "Remove an application before adding another.");
            return;
        }
        apps.push(crate::AudioApp {
            path: path.as_ref().into(),
            name: p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
            volume: 100.0,
        });
        store.set_audio_apps(ModelRc::new(VecModel::from(apps)));
        store.invoke_save_settings();
    }
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>().on_add_playing_app(move |i| {
        if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) {
            let path = app
                .borrow()
                .sources
                .audio_applications
                .get(i as usize)
                .map(|choice| std::path::PathBuf::from(&choice.id));
            if let Some(path) = path {
                add_app(&ui, &path);
            }
        }
    });
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>().on_refresh_sources(move || {
        if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) {
            app.borrow_mut().refresh_sources(&ui, true);
        }
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>().on_choose_folder(move || {
        if let Some(ui) = weak.upgrade() {
            match dialogs::pick_path(&ui, true) {
                Ok(Some(p)) => {
                    let store = ui.global::<crate::Store>();
                    let folder = p.to_string_lossy();
                    if folder != store.get_storage_folder().as_str() {
                        store.set_storage_folder(folder.as_ref().into());
                        store.invoke_save_settings();
                    }
                }
                Err(e) => message(&ui, e.to_string()),
                _ => {}
            }
        }
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>().on_add_audio_app(move || {
        if let Some(ui) = weak.upgrade() {
            match dialogs::pick_path(&ui, false) {
                Ok(Some(p)) => add_app(&ui, &p),
                Err(e) => message(&ui, e.to_string()),
                _ => {}
            }
        }
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>().on_remove_audio_app(move |i| {
        if let Some(ui) = weak.upgrade() {
            let store = ui.global::<crate::Store>();
            let mut apps: Vec<_> = store.get_audio_apps().iter().collect();
            if (i as usize) < apps.len() {
                apps.remove(i as usize);
                store.set_audio_apps(ModelRc::new(VecModel::from(apps)));
            }
        }
    });
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>().on_test_mic(move || {
        let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) else {
            return;
        };
        let store = ui.global::<crate::Store>();
        let mut app = app.borrow_mut();
        app.meter.take();
        app.mic_timer.stop();
        store.set_meter_level(0);
        if store.get_testing_mic() {
            store.set_testing_mic(false);
            return;
        }
        let index = ui.get_mic_index();
        let Some(device) = app.sources.microphones.get(index as usize) else {
            return;
        };
        let meter = match crate::platform::microphone::Meter::open(&device.id) {
            Ok(m) => m,
            Err(e) => {
                message(&ui, format!("Microphone test: {e}"));
                return;
            }
        };
        let weak = ui.as_weak();
        let timer_state = state.clone();
        let start = std::time::Instant::now();
        app.meter = Some(meter);
        store.set_testing_mic(true);
        app.mic_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(100),
            move || {
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                let store = ui.global::<crate::Store>();
                let Some(app) = timer_state.upgrade() else {
                    return;
                };
                let mut app = app.borrow_mut();
                let error = app.meter.as_ref().and_then(|m| m.error());
                let level = app.meter.as_ref().and_then(|m| m.level());
                if ui.get_page() != AppPage::Settings
                    || ui.get_settings_section() != crate::SettingsSection::Audio
                    || index != ui.get_mic_index()
                    || start.elapsed().as_secs() >= 5
                    || error.is_some()
                    || level.is_none()
                {
                    app.meter.take();
                    store.set_testing_mic(false);
                    store.set_meter_level(0);
                    if let Some(error) = error {
                        message(&ui, format!("Microphone test: {error}"));
                    } else if level.is_none() {
                        message(&ui, "The microphone disconnected");
                    }
                    app.mic_timer.stop();
                } else {
                    store.set_meter_level(level.unwrap_or_default() as i32);
                }
            },
        );
    });
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>().on_select_mode(move |mode| {
        if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) {
            crate::features::settings::source_mode(&ui, &app.borrow().sources, mode, None);
        }
    });
    let store = ui.global::<crate::Store>();
    store.on_game_is_selected(|games, name| games.iter().any(|g| g == name));
    store.set_supports_selection(true);
    store.on_clip_is_selected(|ids, id| ids.iter().any(|value| value == id));
    let weak = ui.as_weak();
    ui.global::<crate::Store>().on_toggle_selection(move |id| {
        let Some(ui) = weak.upgrade() else { return };
        let store = ui.global::<crate::Store>();
        let mut ids: Vec<_> = store.get_selected_ids().iter().collect();
        if let Some(i) = ids.iter().position(|v| *v == id) {
            ids.remove(i);
        } else {
            ids.push(id);
        }
        store.set_selected_ids(ModelRc::new(VecModel::from(ids)));
    });
    let weak = ui.as_weak();
    let selection_app = app.clone();
    ui.global::<crate::Store>().on_trash_selection(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut app = selection_app.borrow_mut();
        let ids = app.selection(&ui);
        if !ids.is_empty() {
            let action = if app.browse.view == AppPage::Trash {
                TrashAction::Restore(ids)
            } else {
                TrashAction::Move(ids)
            };
            app.apply_trash(&ui, action);
        }
    });
    let weak = ui.as_weak();
    let state = app.clone();
    store.on_delete_trash(move |all| {
        let Some(ui) = weak.upgrade() else { return };
        if state.borrow().browse.view != AppPage::Trash {
            return;
        }
        let ids = state.borrow().selection(&ui);
        if !all && ids.is_empty() {
            return;
        }
        match dialogs::confirm_trash(&ui, all, ids.len()) {
            Ok(true) => {
                let action = if all {
                    TrashAction::Empty
                } else {
                    TrashAction::Delete(ids)
                };
                state.borrow_mut().apply_trash(&ui, action);
            }
            Ok(false) => {}
            Err(error) => message(&ui, format!("Could not open the confirmation. {error}")),
        }
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>()
        .on_toggle_game_filter(move |game| {
            let Some(ui) = weak.upgrade() else { return };
            let store = ui.global::<crate::Store>();
            let mut selected: Vec<_> = store.get_selected_games().iter().collect();
            if let Some(index) = selected.iter().position(|g| g == &game) {
                selected.remove(index);
            } else {
                if store.get_game_filter_limit() == 1 {
                    selected.clear();
                }
                if selected.len() >= store.get_game_filter_limit() as usize {
                    return;
                }
                selected.push(game);
            }
            store.set_selected_games(ModelRc::new(VecModel::from(selected)));
            ui.invoke_browse_current();
        });
    ui.global::<crate::Store>()
        .on_matching_games(|options, query| {
            let query = query.to_lowercase();
            ModelRc::new(VecModel::from(
                options
                    .iter()
                    .enumerate()
                    .filter(|(_, name)| name.to_lowercase().contains(&query))
                    .map(|(i, _)| i as i32)
                    .collect::<Vec<_>>(),
            ))
        });
    ui.global::<crate::Store>()
        .on_grid_offset(super::library::grid_offset);
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>()
        .on_library_visibility_changed(move || {
            if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) {
                app.borrow_mut().thumbnails.refresh(&ui);
            }
        });
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>()
        .on_grid_viewport(move |y, height, columns, stride| {
            if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) {
                let mut app = app.borrow_mut();
                app.thumbnails.viewport(&ui, y, height, columns, stride);
            }
        });
    ui.global::<crate::Store>().on_game_art(|folder, name| {
        if folder.is_empty() || name.is_empty() {
            return slint::Image::default();
        }
        slint::Image::load_from_path(&clipp_protocol::icon_path(
            std::path::Path::new(folder.as_str()),
            name.as_str(),
        ))
        .unwrap_or_default()
    });
    let game_ui = ui.as_weak();
    ui.global::<crate::Store>().on_add_custom_game(move || {
        let Some(ui) = game_ui.upgrade() else {
            return;
        };
        if !ui.global::<crate::Store>().get_supports_games() {
            message(&ui, "Connect a recorder with game recognition");
            return;
        }
        match dialogs::game_executable(&ui) {
            Ok(Some(exe)) => {
                let stem = exe.file_stem().and_then(OsStr::to_str).unwrap_or_default();
                let title = stem
                    .strip_suffix("-Win64-Shipping")
                    .unwrap_or(stem)
                    .replace(['_', '-'], " ");
                ui.invoke_name_custom_game(
                    exe.to_string_lossy().as_ref().into(),
                    title.trim().into(),
                );
            }
            Ok(None) => {}
            Err(error) => message(&ui, error.to_string()),
        }
    });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>().on_open_game(move |game| {
        if let Some(ui) = weak.upgrade() {
            state.borrow_mut().open_game(&ui, game.to_string());
        }
    });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>()
        .on_favorite_clip(move |id, enabled| {
            if let Some(ui) = weak.upgrade() {
                state.borrow_mut().favorite(&ui, id.to_string(), enabled);
            }
        });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>().on_export_card(move |id| {
        let clip = state
            .borrow()
            .page
            .clips
            .iter()
            .find(|c| c.id == id.as_str())
            .cloned();
        if let (Some(ui), Some(clip)) = (weak.upgrade(), clip) {
            state.borrow_mut().stop_preview(&ui);
            export_clip(&state, &ui, clip);
        }
    });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>().on_trash_card(move |id| {
        if let Some(ui) = weak.upgrade() {
            let mut app = state.borrow_mut();
            app.apply_trash(&ui, TrashAction::Move(vec![id.to_string()]));
        }
    });
    super::previews::attach(ui, app);
    let quick = Rc::clone(app);
    let quick_ui = ui.as_weak();
    ui.global::<crate::Store>()
        .on_quick_microphone(move |index| {
            let state = quick.borrow();
            if let Some(device) = state.sources.microphones.get(index as usize)
                && let Some(ui) = quick_ui.upgrade()
            {
                state.send(&ui, Job::Microphone(device.id.clone()));
            }
        });
    ui.global::<crate::Store>()
        .on_playback_time(|seconds| crate::features::library::timestamp(seconds as u64));
    let weak = ui.as_weak();
    let shortcut_app = Rc::clone(app);
    ui.global::<crate::Store>().on_save_shortcuts(move || {
        if let Some(ui) = weak.upgrade() {
            shortcut_app.borrow().save_shortcuts(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>().on_default_shortcuts(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_shortcut_draft((&clipp_protocol::Settings::default()).into());
        }
    });
    macro_rules! on {
        ($event:ident, |$app:ident, $ui:ident $(, $arg:ident)*| $body:block) => {{
            let app = app.clone();
            let weak = ui.as_weak();
            ui.$event(move |$($arg),*| {
                if let Some($ui) = weak.upgrade() {
                    let $app = &app;
                    $body
                }
            });
        }};
    }

    #[cfg(target_os = "linux")]
    {
        let state = Rc::downgrade(app);
        let weak = ui.as_weak();
        ui.global::<crate::Store>()
            .on_set_start_at_login(move |enabled| {
                if let (Some(app), Some(ui)) = (state.upgrade(), weak.upgrade()) {
                    app.borrow()
                        .request(&ui, Command::SetStartAtLogin { enabled });
                }
            });
        let state = Rc::downgrade(app);
        let weak = ui.as_weak();
        ui.global::<crate::Store>().on_forget_display(move || {
            if let (Some(app), Some(ui)) = (state.upgrade(), weak.upgrade()) {
                app.borrow().request(&ui, Command::ForgetDisplay);
            }
        });
        let state = Rc::downgrade(app);
        let weak = ui.as_weak();
        ui.global::<crate::Store>().on_quit_recorder(move || {
            if let (Some(app), Some(ui)) = (state.upgrade(), weak.upgrade()) {
                app.borrow().request(&ui, Command::Quit);
            }
        });
    }
    on!(on_dispatch, |app, ui| {
        app.borrow_mut().dispatch(&ui);
    });
    on!(on_refresh_player, |app, ui| {
        if let Ok(mut state) = app.try_borrow_mut() {
            state.tick_player(&ui);
        }
    });
    on!(on_register_game, |app, ui, path, name| {
        let name = name.trim();
        if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
            message(&ui, "Enter a game name of up to 256 bytes");
            return;
        }
        app.borrow().request(
            &ui,
            Command::RegisterGame {
                path: path.as_str().into(),
                name: name.into(),
            },
        );
    });
    on!(on_navigate, |app, ui, page| {
        app.borrow_mut().navigate(&ui, page);
    });
    on!(on_history_step, |app, ui, forward| {
        app.borrow_mut().history_step(&ui, forward);
    });
    on!(on_search_changed, |app, ui, _query| {
        app.borrow_mut().search_changed(&ui);
    });
    on!(on_browse_current, |app, ui| {
        app.borrow_mut().browse_current(&ui, 0);
    });
    on!(on_change_page, |app, ui, next| {
        app.borrow_mut().change_page(&ui, next);
    });
    on!(on_open_clip, |app, ui, id, fullscreen| {
        app.borrow_mut().open_card(&ui, id.as_str(), fullscreen);
    });
    on!(on_reconnect, |app, ui| {
        app.borrow().connect(&ui);
    });
    on!(on_reopen, |app, ui, id| {
        let mut app = app.borrow_mut();
        if ui.get_connected() {
            if !id.is_empty() {
                app.open(&ui, id.as_str());
            }
        } else {
            if !id.is_empty() {
                app.pending_clip = Some(id.to_string());
            }
            if !ui.get_connecting() {
                app.connect(&ui);
            }
        }
    });
    on!(on_refresh_sources, |app, ui| {
        app.borrow_mut().refresh_sources(&ui, true);
    });
    on!(on_toggle_buffer, |app, ui| {
        app.borrow_mut().toggle_buffer(&ui);
    });
    on!(on_save_clip, |app, ui| {
        app.borrow().save_clip(&ui);
    });
    on!(on_take_screenshot, |app, ui| {
        app.borrow().request(&ui, Command::Screenshot);
    });
    on!(on_toggle_session, |app, ui| {
        app.borrow().toggle_session(&ui);
    });
    on!(on_add_bookmark, |app, ui| {
        app.borrow().request(&ui, Command::Bookmark);
    });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>()
        .on_toggle_hardware_acceleration(move || {
            if let Some(ui) = weak.upgrade() {
                state.borrow_mut().toggle_hardware_acceleration(&ui);
            }
        });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>().on_select_theme(move |index| {
        if let Some(ui) = weak.upgrade() {
            state.borrow_mut().select_theme(&ui, index);
        }
    });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>().on_save_settings(move || {
        if let Some(ui) = weak.upgrade() {
            state.borrow_mut().save_settings(&ui);
        }
    });
    on!(on_check_for_updates, |app, ui| {
        app.borrow().request_update(&ui, Command::CheckForUpdates);
    });
    on!(on_set_auto_check, |app, ui, enabled| {
        app.borrow()
            .request_update(&ui, Command::SetAutoUpdateCheck { enabled });
    });
    on!(on_set_prereleases, |app, ui, allow_prereleases| {
        app.borrow()
            .request_update(&ui, Command::SetUpdateChannel { allow_prereleases });
    });
    on!(on_update_action, |app, ui, action| {
        if action == crate::UpdateAction::Install {
            match dialogs::confirm_update(&ui) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    ui.set_update_error(error.to_string().into());
                    return;
                }
            }
        }
        app.borrow().update_action(&ui, action);
    });
    #[cfg(windows)]
    on!(on_uninstall, |app, ui| {
        let result = dialogs::confirm_uninstall(&ui).and_then(|confirmed| {
            if confirmed {
                app.borrow().uninstall(&ui)?;
                ui.set_update_error("".into());
            }
            Ok(())
        });
        if let Err(error) = result {
            ui.set_update_error(error.to_string().into());
        }
    });
    on!(on_export_file, |app, ui| {
        let clip = app.borrow().selected.clone();
        if let Some(clip) = clip {
            export_clip(app, &ui, clip);
        }
    });
    on!(on_trash_clip, |app, ui| {
        app.borrow_mut().set_trashed(&ui, true);
    });
    on!(on_restore_clip, |app, ui| {
        app.borrow_mut().set_trashed(&ui, false);
    });
    on!(on_delete_clip, |app, ui| {
        let clip = app.borrow().selected.clone();
        if ui.get_selected_trashed()
            && let Some(clip) = clip
        {
            match dialogs::confirm_delete(&ui, &clip.title, clip.kind == "screenshot") {
                Ok(true) => {
                    let mut app = app.borrow_mut();
                    if app
                        .selected
                        .as_ref()
                        .is_some_and(|selected| selected.id == clip.id)
                    {
                        app.close_clip(&ui);
                    }
                    app.apply_trash(&ui, TrashAction::Delete(vec![clip.id]));
                }
                Ok(false) => {}
                Err(error) => message(&ui, format!("Could not open the confirmation. {error}")),
            }
        }
    });
    let weak = ui.as_weak();
    let playback_app = Rc::clone(app);
    ui.global::<crate::Store>().on_retry_playback(move || {
        if let Some(ui) = weak.upgrade()
            && !ui.get_playback_error().is_empty()
        {
            playback_app.borrow_mut().start_player(&ui, None);
        }
    });
    let speed_app = app.clone();
    let speed_ui = ui.as_weak();
    ui.global::<crate::Store>().on_cycle_speed(move || {
        let Some(ui) = speed_ui.upgrade() else { return };
        let state = speed_app.borrow();
        if let Some(player) = &state.player {
            match player.cycle_speed() {
                Ok(rate) => ui.global::<crate::Store>().set_playback_rate(rate),
                Err(_) => message(&ui, "This video does not support that playback speed."),
            }
        }
    });
    on!(on_play_toggle, |app, ui| {
        app.borrow_mut().toggle_player(&ui);
    });
    on!(on_mute_toggle, |app, ui| {
        app.borrow_mut().toggle_playback_mute(&ui);
    });
    on!(on_change_playback_volume, |app, ui, volume| {
        app.borrow_mut().change_playback_volume(&ui, volume);
    });
    on!(on_save_playback_volume, |app, ui| {
        app.borrow_mut().save_playback_volume(&ui);
    });
    on!(on_seek, |app, ui, value| {
        app.borrow_mut().seek_player(&ui, value);
    });
    on!(on_jump_mark, |app, ui| {
        app.borrow_mut().jump_mark(&ui);
    });

    let close = Rc::downgrade(app);
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let (Some(app), Some(ui)) = (close.upgrade(), weak.upgrade()) {
            let mut app = app.borrow_mut();
            app.stop_preview(&ui);
            app.stop_player(&ui);
            app.submit_preset(&ui, false, false);
        }
        slint::CloseRequestResponse::HideWindow
    });
}

impl App {
    fn dispatch(&mut self, ui: &Dashboard) {
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Render(result) => self.render_accepted(ui, result),
                Update::Connecting => {
                    ui.set_connecting(true);
                    ui.set_status_title("Connecting to recorder".into());
                }
                Update::Offline(error) => {
                    ui.set_connecting(false);
                    ui.set_connected(false);
                    ui.global::<crate::Store>().set_detected_game("".into());
                    ui.global::<crate::Store>()
                        .set_detected_game_icon(slint::Image::default());
                    ui.set_status_title("Recorder offline".into());
                    ui.set_buffer_active(false);
                    ui.set_session_active(false);
                    ui.set_can_save(false);
                    message(ui, error);
                }
                Update::SettingsResult(result) => self.settings_result(ui, result),
                Update::Status(status) => self.update_status(ui, *status),
                Update::PresetResult(path, removed, result) => {
                    self.preset_result(ui, path, removed, result)
                }
                Update::UpdaterResult(result) => self.update_result(ui, result),
                Update::ShortcutsResult(result) => {
                    ui.set_shortcuts_pending(false);
                    if let Err(e) = result {
                        ui.set_shortcut_draft(ui.get_saved_shortcuts());
                        message(ui, e);
                    }
                }
                Update::TrashSettled(count) => {
                    self.pending_trash.drain(..count);
                }
                Update::Favorite(id, result) => {
                    if let Some((count, enabled)) = self.pending_favorites.get_mut(&id) {
                        *count -= 1;
                        if *count == 0 {
                            if result.is_ok()
                                && let Some(clip) =
                                    self.selected.as_mut().filter(|clip| clip.id == id)
                            {
                                clip.favorite = *enabled;
                                let store = ui.global::<crate::Store>();
                                let mut card = store.get_selected_clip();
                                card.favorite = clip.favorite;
                                store.set_selected_clip(card);
                            }
                            self.pending_favorites.remove(&id);
                        }
                    }
                    if let Err(e) = result {
                        message(ui, e);
                    }
                }
                Update::Library { browse, page } => self.update_library(ui, browse, page),
                Update::Detail { token, result } => self.finish_clip_request(ui, token, result),
                Update::Sources(sources) => self.update_sources(ui, sources),
                Update::Message(text) => message(ui, text),
            }
        }
        self.tick_player(ui);
    }
}
