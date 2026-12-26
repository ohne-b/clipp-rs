use super::*;

fn defaults() -> Shortcuts {
    Shortcuts {
        replay: "F8".into(),
        bookmark: "F8".into(),
        session: "Alt+F7".into(),
        screenshot: "F7".into(),
        ..Default::default()
    }
}

fn select_mode(ui: &Dashboard, mode: i32) {
    let store = ui.global::<Store>();
    let target = match mode {
        0 => "Primary display",
        1 => "Automatically detect a game",
        _ => library::RACING_GAME,
    };
    store.set_mode_targets(strings(&[target]));
    store.set_mode_indices([0].as_slice().into());
    store.set_mode_index(0);
    store.set_automatic_game(mode == 1);
    ui.set_capture_source(
        if mode == 1 {
            library::RACING_GAME
        } else {
            target
        }
        .into(),
    );
    ui.set_source_is_window(mode != 0);
}

pub fn connect(ui: &Dashboard) {
    let store = ui.global::<Store>();
    ui.set_app_version("Browser preview".into());
    ui.set_update(UpdateView {
        status: "Updates are available in the Windows app.".into(),
        ..Default::default()
    });
    ui.set_saved_shortcuts(defaults());
    ui.set_save_keycaps(strings(&["F8"]));
    ui.set_session_keycaps(strings(&["Alt", "F7"]));
    ui.set_session_shortcut_display("Alt+F7".into());
    ui.set_clip_shortcut_display("F8".into());
    ui.set_buffer_active(true);
    ui.set_can_save(true);
    ui.set_status_title("Sample library".into());
    ui.set_quality_options(strings(&[
        "5 Mbps", "10 Mbps", "15 Mbps", "20 Mbps", "30 Mbps", "50 Mbps", "100 Mbps",
    ]));
    ui.set_system_index(1);
    store.set_has_screenshot_support(true);
    store.set_has_recording_options(true);
    store.set_has_preferences(true);
    store.set_has_encoding(true);
    store.set_encoder_options(strings(&[
        "Automatic",
        "Software",
        "NVIDIA NVENC",
        "Intel Quick Sync",
        "AMD AMF",
    ]));
    store.set_decoder_name("Windows".into());
    store.set_has_push_to_talk(true);
    store.set_manual_update_help("Updates are available in the desktop app.".into());
    store.set_active_system_audio("Default output".into());
    store.set_recording_quality("1080p · 60 FPS".into());
    store.set_format_options(strings(&["H.264", "HEVC", "AV1"]));
    store.set_audio_rate_options(strings(&["160 kbps", "256 kbps", "320 kbps"]));
    store.set_audio_rate_index(1);
    store.set_storage_folder("Sample library".into());
    store.set_detected_game_icon(library::racing_icon());
    store.set_source_mode(1);
    select_mode(ui, 1);

    let weak = ui.as_weak();
    store.on_select_mode(move |mode| select_mode(&weak.unwrap(), mode));
    let weak = ui.as_weak();
    store.on_save_settings(move || {
        let ui = weak.unwrap();
        let store = ui.global::<Store>();
        let option = |options: ModelRc<SharedString>, index: i32| {
            options.row_data(index as usize).unwrap_or_default()
        };
        let size = option(ui.get_size_options(), ui.get_size_index());
        let fps = option(ui.get_fps_options(), ui.get_fps_index());
        store.set_recording_quality(format!("{size} · {fps}").into());
        store.set_active_system_audio(option(ui.get_system_options(), ui.get_system_index()));
        store.set_active_microphone(ui.get_mic_index());
        ui.set_replay_duration([15, 30, 60, 120, 180, 300][ui.get_buffer_index() as usize]);
    });
    let weak = ui.as_weak();
    store.on_quick_microphone(move |index| {
        let ui = weak.unwrap();
        ui.set_mic_index(index);
        ui.global::<Store>().set_active_microphone(index);
    });
    let weak = ui.as_weak();
    ui.on_toggle_buffer(move || {
        let ui = weak.unwrap();
        ui.set_buffer_active(!ui.get_buffer_active());
        ui.set_can_save(ui.get_buffer_active());
    });
    let weak = ui.as_weak();
    store.on_default_shortcuts(move || weak.unwrap().set_shortcut_draft(defaults()));
    let weak = ui.as_weak();
    store.on_save_shortcuts(move || {
        let ui = weak.unwrap();
        ui.set_saved_shortcuts(ui.get_shortcut_draft());
        if ui.get_saved_shortcuts().replay.is_empty() {
            ui.set_save_keycaps(ModelRc::default());
        } else {
            ui.set_save_keycaps(strings(&["F8"]));
        }
        if ui.get_saved_shortcuts().session.is_empty() {
            ui.set_session_keycaps(ModelRc::default());
        } else {
            ui.set_session_keycaps(strings(&["Alt", "F7"]));
        }
    });
    let weak = ui.as_weak();
    store.on_record_shortcut(move |row| {
        if row >= 0 {
            desktop_only(&weak.unwrap())
        }
    });
    // The preview never requests screen, microphone, disk or global keyboard access.
    let unavailable = || {
        let weak = ui.as_weak();
        move || desktop_only(&weak.unwrap())
    };
    ui.on_toggle_session(unavailable());
    ui.on_save_clip(unavailable());
    ui.on_take_screenshot(unavailable());
    ui.on_refresh_sources(unavailable());
    store.on_refresh_sources(unavailable());
    store.on_choose_folder(unavailable());
    store.on_add_audio_app(unavailable());
    store.on_test_mic(unavailable());
    store.on_add_custom_game(unavailable());
}
