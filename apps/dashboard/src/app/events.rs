use super::{App, message};
use crate::{
    Dashboard,
    features::library::export_name,
    platform::{
        client::{Job, Update},
        dialogs,
    },
};
use clipp_protocol::Command;
use slint::ComponentHandle;
use std::{cell::RefCell, ffi::OsStr, rc::Rc};

pub(super) fn attach(ui: &Dashboard, app: &Rc<RefCell<App>>) {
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
                state.borrow().request(
                    &ui,
                    Command::Favorite {
                        id: id.to_string(),
                        enabled,
                    },
                    "Favorites updated",
                    "Saving favorite…",
                );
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
            "Custom game saved",
            "Saving custom game…",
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
    on!(on_open_clip, |app, ui, id| {
        app.borrow_mut().open(&ui, id.as_str());
    });
    on!(on_close_player, |app, ui| {
        app.borrow_mut().close_clip(&ui);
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
        app.borrow().send(&ui, Job::Sources);
    });
    on!(on_toggle_buffer, |app, ui| {
        app.borrow().toggle_buffer(&ui);
    });
    on!(on_save_clip, |app, ui| {
        app.borrow().save_clip(&ui);
    });
    on!(on_take_screenshot, |app, ui| {
        app.borrow()
            .request(&ui, Command::Screenshot, "", "Taking screenshot…");
    });
    on!(on_toggle_session, |app, ui| {
        app.borrow().toggle_session(&ui);
    });
    on!(on_add_bookmark, |app, ui| {
        app.borrow()
            .request(&ui, Command::Bookmark, "", "Adding bookmark…");
    });
    on!(on_save_settings, |app, ui| {
        app.borrow().save_settings(&ui);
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
            let screenshot = clip.kind == "screenshot";
            let name = export_name(&clip.title, screenshot);
            match dialogs::export_destination(&ui, OsStr::new(&name), screenshot) {
                Ok(Some(path)) => app.borrow().request(
                    &ui,
                    Command::Export { id: clip.id, path },
                    "",
                    "Exporting original…",
                ),
                Ok(None) => {}
                Err(error) => message(&ui, format!("Could not open the export dialog. {error}")),
            }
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
                    app.request(
                        &ui,
                        Command::Purge { id: clip.id },
                        "",
                        "Deleting library item…",
                    );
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
            playback_app.borrow_mut().start_player(&ui);
        }
    });
    on!(on_play_toggle, |app, ui| {
        app.borrow_mut().with_player(&ui, |player| player.toggle());
    });
    on!(on_mute_toggle, |app, ui| {
        app.borrow_mut().with_player(&ui, |player| {
            ui.set_muted(player.mute()?);
            Ok(())
        });
    });
    on!(on_seek, |app, ui, value| {
        app.borrow_mut().with_player(&ui, |player| {
            player.seek(value)?;
            ui.set_play_position(value.clamp(0.0, 1.0));
            Ok(())
        });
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
            let _ = app.jobs.try_send(Job::Stop);
        }
        slint::CloseRequestResponse::HideWindow
    });
}

impl App {
    fn dispatch(&mut self, ui: &Dashboard) {
        while let Ok(update) = self.updates.try_recv() {
            match update {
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
                Update::Status(status) => self.update_status(ui, status),
                Update::UpdaterResult(result) => self.update_result(ui, result),
                Update::ShortcutsResult(result) => {
                    ui.set_shortcuts_pending(false);
                    message(
                        ui,
                        result
                            .map(|()| "Shortcuts saved".to_owned())
                            .unwrap_or_else(|e| e),
                    );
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
