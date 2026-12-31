use super::{App, message};
use crate::{
    AppPage, Dashboard,
    features::library::export_name,
    platform::{
        client::{Job, Update},
        dialogs,
    },
};
use clipp_protocol::{Clip, Command, TrashAction};
use slint::ComponentHandle;
use std::{cell::RefCell, ffi::OsStr, path::Path, rc::Rc};

fn export_details(clip: &Clip) -> (String, String, &'static str) {
    let ext = if clip.kind == "screenshot" {
        "png"
    } else {
        "mp4"
    };
    let name = export_name(&clip.title, clip.created_ms, ext);
    (clip.id.clone(), name, ext)
}

fn export_clip(app: &RefCell<App>, ui: &Dashboard, details: (String, String, &str)) {
    let (id, name, ext) = details;
    match dialogs::export_destination(ui, OsStr::new(&name), ext) {
        Ok(Some(path)) => app.borrow().request(ui, Command::Export { id, path }),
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
    fn add_app(ui: &Dashboard, p: &Path) {
        let store = ui.global::<crate::Store>();
        let mut apps: Vec<_> = store.get_audio_apps().iter().collect();
        let path = p.to_string_lossy();
        let key = clipp_protocol::executable_key(p);
        if apps
            .iter()
            .any(|a| clipp_protocol::executable_key(a.path.as_str().as_ref()) == key)
        {
            message(ui, "This application is already in the audio mix.");
            return;
        }
        if apps.len() >= clipp_protocol::MAX_AUDIO_APPLICATIONS {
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
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>()
        .on_refresh_capture_sources(move || {
            if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade())
                && ui.get_connected()
                && ui.get_page() == AppPage::Settings
                && ui.get_settings_section() == crate::SettingsSection::Capture
            {
                app.borrow().send(&ui, Job::RefreshCaptureSources);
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
    ui.global::<crate::Store>().on_add_audio_device(move |i| {
        let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) else {
            return;
        };
        let app = app.borrow();
        let Some(device) = crate::features::settings::output_devices(&app.sources).nth(i as usize)
        else {
            return;
        };
        let store = ui.global::<crate::Store>();
        let mut devices: Vec<_> = store.get_audio_devices().iter().collect();
        if devices.iter().any(|d| d.path.as_str() == device.id) {
            message(&ui, "This output device is already recorded.");
            return;
        }
        if devices.len() >= clipp_protocol::MAX_AUDIO_DEVICES {
            message(&ui, "Remove an output device before adding another.");
            return;
        }
        devices.push(crate::AudioApp {
            path: device.id.as_str().into(),
            name: device.label.as_str().into(),
            volume: 100.0,
        });
        store.set_audio_devices(ModelRc::new(VecModel::from(devices)));
        drop(app);
        store.invoke_save_settings();
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>()
        .on_remove_audio_device(move |i| {
            if let Some(ui) = weak.upgrade() {
                let store = ui.global::<crate::Store>();
                let mut devices: Vec<_> = store.get_audio_devices().iter().collect();
                if (i as usize) < devices.len() {
                    devices.remove(i as usize);
                    store.set_audio_devices(ModelRc::new(VecModel::from(devices)));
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
        if store.get_testing_mic() {
            app.stop_mic_test(&ui);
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
                let reading = app.meter.as_ref().map_or(Ok(None), |m| m.poll());
                if let Ok(Some(level)) = reading
                    && ui.get_page() == AppPage::Settings
                    && ui.get_settings_section() == crate::SettingsSection::Audio
                    && index == ui.get_mic_index()
                    && start.elapsed().as_secs() < 5
                {
                    store.set_meter_level(level as i32);
                    return;
                }
                app.stop_mic_test(&ui);
                match reading {
                    Err(error) => message(&ui, format!("Microphone test: {error}")),
                    Ok(None) => message(&ui, "The microphone disconnected"),
                    Ok(Some(_)) => {}
                }
            },
        );
    });
    let weak = ui.as_weak();
    let state = Rc::downgrade(app);
    ui.global::<crate::Store>().on_select_mode(move |mode| {
        if let (Some(ui), Some(app)) = (weak.upgrade(), state.upgrade()) {
            crate::features::settings::source_mode(&ui, &app.borrow().sources, mode);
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
    macro_rules! on {
        ($event:ident, $($handler:tt)*) => {
            on!(ui.$event, $($handler)*);
        };
        ($target:ident.$event:ident, |$app:ident, $ui:ident $(, $arg:ident)*| $body:block) => {{
            let app = app.clone();
            let weak = ui.as_weak();
            $target.$event(move |$($arg),*| {
                if let Some($ui) = weak.upgrade() {
                    let $app = &app;
                    $body
                }
            });
        }};
    }

    on!(store.on_trash_selection, |app, ui| {
        let mut app = app.borrow_mut();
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
    on!(store.on_delete_trash, |app, ui, all| {
        if app.borrow().browse.view != AppPage::Trash {
            return;
        }
        let ids = app.borrow().selection(&ui);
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
                app.borrow_mut().apply_trash(&ui, action);
            }
            Ok(false) => {}
            Err(error) => message(&ui, format!("Could not open the confirmation. {error}")),
        }
    });
    let weak = ui.as_weak();
    store.on_toggle_game_filter(move |game| {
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
    store.on_matching_games(|options, query| {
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
    store.on_grid_offset(super::library::grid_offset);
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
    on!(store.on_open_game, |app, ui, game| {
        app.borrow_mut().open_game(&ui, game.to_string());
    });
    on!(store.on_favorite_clip, |app, ui, id, enabled| {
        app.borrow_mut().favorite(&ui, id.to_string(), enabled);
    });
    on!(store.on_drag_card, |app, ui, id| {
        let mut app = app.borrow_mut();
        app.stop_preview(&ui);
        let path = app
            .page
            .clips
            .iter()
            .find(|c| c.id == id.as_str() && !c.trashed)
            .map(|c| c.path.clone())
            .filter(|path| path.is_file());
        #[cfg(windows)]
        let started = path.is_some_and(|path| dialogs::drag_file(&ui, &path).is_ok());
        #[cfg(target_os = "macos")]
        let started = {
            drop(app);
            path.is_some_and(|path| dialogs::drag_file(&path))
        };
        #[cfg(target_os = "linux")]
        let started = path
            .zip(app.drag.as_mut())
            .is_some_and(|(path, drag)| drag.start(&ui, &path).is_ok());
        if !started {
            message(
                &ui,
                "Couldn’t share the file. Check the original and try again.",
            );
        }
    });
    let weak = ui.as_weak();
    let state = app.clone();
    ui.global::<crate::Store>().on_export_card(move |id| {
        let details = state
            .borrow()
            .page
            .clips
            .iter()
            .find(|c| c.id == id.as_str())
            .map(export_details);
        if let (Some(ui), Some(details)) = (weak.upgrade(), details) {
            state.borrow_mut().stop_preview(&ui);
            export_clip(&state, &ui, details);
        }
    });
    on!(store.on_trash_card, |app, ui, id| {
        app.borrow_mut()
            .apply_trash(&ui, TrashAction::Move(vec![id.to_string()]));
    });
    super::previews::attach(ui, app);
    let quick = Rc::clone(app);
    let quick_ui = ui.as_weak();
    ui.global::<crate::Store>()
        .on_quick_microphone(move |index| {
            let state = quick.borrow();
            if let Some(device) = state.sources.microphones.get(index as usize)
                && let Some(ui) = quick_ui.upgrade()
                && state.send(&ui, Job::Microphone(device.id.clone()))
            {
                App::microphone_queued(&ui, index);
            }
        });
    store.on_playback_time(|seconds| crate::features::library::timestamp(seconds as u64));
    on!(store.on_save_shortcuts, |app, ui| {
        app.borrow().save_shortcuts(&ui);
    });
    let weak = ui.as_weak();
    ui.global::<crate::Store>().on_default_shortcuts(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_shortcut_draft((&clipp_protocol::Settings::default()).into());
        }
    });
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
        ui.global::<crate::Store>().on_quit_recorder(move || {
            if let (Some(app), Some(ui)) = (state.upgrade(), weak.upgrade()) {
                app.borrow().request(&ui, Command::Quit);
            }
        });
    }
    #[cfg(target_os = "linux")]
    {
        let state = Rc::downgrade(app);
        let weak = ui.as_weak();
        ui.global::<crate::Store>().on_forget_display(move || {
            if let (Some(app), Some(ui)) = (state.upgrade(), weak.upgrade()) {
                app.borrow().request(&ui, Command::ForgetDisplay);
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
        if app.closing {
            return;
        }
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
    on!(on_toggle_buffer, |app, ui| {
        app.borrow_mut().toggle_buffer(&ui);
    });
    on!(on_save_clip, |app, ui| {
        app.borrow().save_clip(&ui);
    });
    on!(on_take_screenshot, |app, ui| {
        app.borrow().take_screenshot(&ui);
    });
    on!(on_toggle_session, |app, ui| {
        app.borrow().toggle_session(&ui);
    });
    on!(on_add_bookmark, |app, ui| {
        app.borrow().request(&ui, Command::Bookmark);
    });
    on!(store.on_toggle_hardware_acceleration, |app, ui| {
        app.borrow_mut().toggle_hardware_acceleration(&ui);
    });
    on!(store.on_select_theme, |app, ui, index| {
        app.borrow_mut().select_theme(&ui, index);
    });
    on!(store.on_save_settings, |app, ui| {
        app.borrow_mut().save_settings(&ui);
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
                crate::platform::installation::uninstall(
                    &app.borrow().update,
                    ui.get_update_pending() || ui.get_update().busy,
                )?;
                ui.set_update_error("".into());
            }
            Ok(())
        });
        if let Err(error) = result {
            ui.set_update_error(error.to_string().into());
        }
    });
    on!(on_export_file, |app, ui| {
        let details = app.borrow().selected.as_ref().map(export_details);
        if let Some(details) = details {
            export_clip(app, &ui, details);
        }
    });
    on!(on_trash_clip, |app, ui| {
        app.borrow_mut().set_trashed(&ui, true);
    });
    on!(on_restore_clip, |app, ui| {
        app.borrow_mut().set_trashed(&ui, false);
    });
    on!(on_delete_clip, |app, ui| {
        if !ui.get_selected_trashed() {
            return;
        }
        let (id, title, screenshot) = {
            let app = app.borrow();
            let Some(clip) = &app.selected else { return };
            (
                clip.id.clone(),
                clip.title.clone(),
                clip.kind == "screenshot",
            )
        };
        match dialogs::confirm_delete(&ui, &title, screenshot) {
            Ok(true) => {
                let mut app = app.borrow_mut();
                if app.selected.as_ref().is_some_and(|clip| clip.id == id) {
                    app.close_clip(&ui);
                }
                app.apply_trash(&ui, TrashAction::Delete(vec![id]));
            }
            Ok(false) => {}
            Err(error) => message(&ui, format!("Could not open the confirmation. {error}")),
        }
    });
    on!(store.on_retry_playback, |app, ui| {
        if !ui.get_playback_error().is_empty() {
            app.borrow_mut().start_player(&ui, None);
        }
    });
    on!(store.on_cycle_speed, |app, ui| {
        let state = app.borrow();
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
            // Queued IPC callbacks can still run after Slint hides the window.
            app.closing = true;
            app.cancel_navigation();
            app.stop_preview(&ui);
            app.stop_player(&ui);
            app.submit_preset(&ui, false, false);
        }
        slint::CloseRequestResponse::HideWindow
    });
}

#[cfg(target_os = "linux")]
#[test]
fn caption_close_stops_playback_and_queues_the_last_preset_edit() -> anyhow::Result<()> {
    use std::sync::mpsc;

    let ui = crate::test_dashboard()?;
    let (tx, jobs) = mpsc::sync_channel(4);
    let _app = super::bind_dashboard(&ui, None, tx, mpsc::channel().1);
    let dir = tempfile::tempdir()?;
    let _frame = crate::platform::frame::InstanceWindow::attach(&ui, dir.path().join("test.sock"))?;
    ui.set_integrated_frame(true);
    ui.show()?;

    let store = ui.global::<crate::Store>();
    store.invoke_edit_preset("/games/arena".into(), "Arena".into());
    store.set_preset_name("Final edit".into());
    ui.set_player_open(true);
    ui.set_playing(true);
    store.set_preview_id("preview".into());
    store.set_preview_muted(false);
    ui.invoke_window_close();

    assert!(!ui.window().is_visible());
    assert!(!ui.get_player_open() && !ui.get_playing());
    assert!(store.get_preview_id().is_empty() && store.get_preview_muted());
    for expected in ["Arena", "Final edit"] {
        let Job::Preset(Command::SaveGamePreset { preset }) = jobs.try_recv()? else {
            anyhow::bail!("Expected a preset save")
        };
        assert_eq!(preset.name, expected);
    }
    assert!(jobs.try_recv().is_err());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn caption_close_discards_queued_details_and_rejects_late_opens() -> anyhow::Result<()> {
    use std::sync::mpsc;

    let ui = crate::test_dashboard()?;
    let (tx, jobs) = mpsc::sync_channel(4);
    let (updates, rx) = mpsc::channel();
    let app = super::bind_dashboard(&ui, None, tx, rx);
    let dir = tempfile::tempdir()?;
    let _frame = crate::platform::frame::InstanceWindow::attach(&ui, dir.path().join("test.sock"))?;
    ui.set_integrated_frame(true);
    ui.show()?;
    ui.set_connected(true);
    ui.invoke_open_clip("queued".into(), false);
    let Job::Detail { id, token } = jobs.try_recv()? else {
        anyhow::bail!("Expected a clip request")
    };
    let clip: clipp_protocol::Clip = serde_json::from_value(serde_json::json!({
        "id": id, "title": "Queued", "kind": "clip", "path": dir.path().join("queued.mp4"),
        "duration_ms": 1000, "bytes": 1, "created_ms": 0
    }))?;
    app.borrow_mut().page.clips.push(clip.clone());
    updates
        .send(Update::Detail {
            token,
            result: Ok(clip),
        })
        .unwrap();
    updates
        .send(Update::Message("Save complete".into()))
        .unwrap();

    ui.set_connected(false);
    ui.set_connecting(true);
    ui.invoke_reopen("pending".into());
    assert!(app.borrow().pending_clip.is_some());
    ui.invoke_window_close();
    ui.invoke_dispatch();
    assert_eq!(ui.get_message(), "Save complete");
    assert!(!ui.get_player_open());
    assert!(app.borrow().pending_clip.is_none());

    ui.invoke_reopen("late".into());
    assert!(app.borrow().pending_clip.is_none());
    ui.set_library_ready(true);
    ui.invoke_open_clip("queued".into(), false);
    ui.global::<crate::Store>()
        .invoke_hover_clip("queued".into(), true);
    assert!(ui.global::<crate::Store>().get_preview_id().is_empty());
    ui.set_connected(true);
    ui.invoke_open_clip("queued".into(), true);
    assert!(jobs.try_recv().is_err());
    assert!(!ui.get_player_open());
    let state = app.borrow();
    assert!(state.requested_clip.is_none() && state.selected.is_none());
    assert!(state.media.is_none() && state.player.is_none());
    Ok(())
}

impl App {
    pub(super) fn stop_mic_test(&mut self, ui: &Dashboard) {
        self.mic_timer.stop();
        self.meter.take();
        let store = ui.global::<crate::Store>();
        store.set_testing_mic(false);
        store.set_meter_level(0);
    }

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
                Update::MicrophoneResult {
                    status,
                    result,
                    from_settings,
                } => {
                    // Replies arrive in order. Only the last one ends the pending selection.
                    let store = ui.global::<crate::Store>();
                    store.set_pending_microphones(store.get_pending_microphones() - 1);
                    if let Some(status) = status {
                        self.update_status(ui, *status, result.as_ref().err().map(String::as_str));
                    }
                    if from_settings {
                        self.settings_result(ui, result);
                    } else if let Err(error) = result {
                        message(ui, error);
                    }
                }
                Update::Status(status) => self.update_status(ui, *status, None),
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
                Update::Library { token, page } => self.update_library(ui, token, page),
                Update::Detail { token, result } => self.finish_clip_request(ui, token, result),
                Update::Sources(sources) => self.update_sources(ui, sources),
                Update::Message(text) => message(ui, text),
            }
        }
        self.tick_player(ui);
    }
}

#[test]
fn additional_output_devices_are_distinct_named_endpoints() -> anyhow::Result<()> {
    use slint::Model;
    use std::{cell::Cell, sync::mpsc};

    let ui = crate::test_dashboard()?;
    let app = super::bind_dashboard(&ui, None, mpsc::sync_channel(1).0, mpsc::channel().1);
    let store = ui.global::<crate::Store>();
    let choice = |id: &str, label: &str| clipp_protocol::Choice {
        id: id.into(),
        label: label.into(),
    };
    let mut outputs = vec![
        choice("", "Off"),
        choice("default", "Windows default"),
        choice(clipp_protocol::APPLICATION_AUDIO, "Specific applications"),
        choice("Missing", "Current system audio"),
    ];
    outputs.extend((0..=8).map(|i| choice(&format!("Output {i}"), &format!("Output {i}"))));
    app.borrow_mut().sources.desktop_audio = outputs;
    let saves = Rc::new(Cell::new(0));
    let count = saves.clone();
    store.on_save_settings(move || count.set(count.get() + 1));

    store.invoke_add_audio_device(0);
    let names = || {
        let devices = store.get_audio_devices();
        devices
            .iter()
            .map(|d| d.path.to_string())
            .collect::<Vec<_>>()
    };
    if !cfg!(windows) {
        assert!(names().is_empty());
        return Ok(());
    }
    assert_eq!(names(), ["Output 0"]);
    store.invoke_add_audio_device(0);
    assert_eq!(ui.get_message(), "This output device is already recorded.");
    for i in 1..=8 {
        store.invoke_add_audio_device(i);
    }
    assert_eq!(
        ui.get_message(),
        "Remove an output device before adding another."
    );
    assert_eq!(names().len(), 8);
    assert_eq!(saves.get(), 8);
    store.invoke_remove_audio_device(0);
    assert_eq!(names()[0], "Output 1");

    let mut settings = clipp_protocol::Settings {
        preferences: Some(Default::default()),
        ..Default::default()
    };
    let app = app.borrow();
    settings = crate::features::settings::read(&ui, settings, &app.sources, &app.settings_choices);
    let saved = settings.preferences.unwrap().devices;
    assert_eq!(saved.len(), 7);
    assert_eq!((saved[0].name.as_str(), saved[0].volume), ("Output 1", 100));
    Ok(())
}

#[test]
fn audio_mixer_uses_platform_identity_and_limits_the_mix_to_eight_apps() -> anyhow::Result<()> {
    use slint::Model;
    use std::{cell::Cell, sync::mpsc};

    #[cfg(unix)]
    let (picked, running, alias) = ("/Games/A", "/Games/a", "/Games/./A");
    #[cfg(windows)]
    let (picked, running, alias) = (r"C:\Games\Å.exe", r"C:\Games\B.exe", r"\\?\c:\games\å.EXE");

    let ui = crate::test_dashboard()?;
    let app = super::bind_dashboard(&ui, None, mpsc::sync_channel(1).0, mpsc::channel().1);
    let store = ui.global::<crate::Store>();
    let add = |path: &str| {
        app.borrow_mut().sources.audio_applications = vec![clipp_protocol::Choice {
            id: path.into(),
            label: "Game".into(),
        }];
        store.invoke_add_playing_app(0);
    };
    let saves = Rc::new(Cell::new(0));
    let count = saves.clone();
    store.on_save_settings(move || count.set(count.get() + 1));

    add(picked);
    add(running);
    assert!(
        store
            .get_audio_apps()
            .iter()
            .map(|app| app.path.to_string())
            .eq([picked, running])
    );

    add(alias);
    add(running);
    assert_eq!(
        ui.get_message(),
        "This application is already in the audio mix."
    );
    assert_eq!(saves.get(), 2);
    for i in 2..=8 {
        add(&format!("{picked}{i}.exe"));
    }
    assert_eq!(
        ui.get_message(),
        "Remove an application before adding another."
    );
    assert_eq!(store.get_audio_apps().row_count(), 8);
    assert_eq!(saves.get(), 8);
    Ok(())
}
