use crate::platform::{ENCODERS, FORMATS, REQUIRE_WINDOW_SELECTION};
use crate::{Dashboard, Shortcuts, Store};
use clipp_protocol::{
    AUTO_GAME, AudioBitrate, AudioTracks, Choice, DEFAULT_SCREENSHOT_HOTKEY, Settings, Sources,
    VideoFormat,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

pub(crate) const SIZES: [(u32, u32); 6] = [
    (640, 360),
    (854, 480),
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];
pub(crate) const FPS: [u32; 4] = [24, 30, 60, 120];
pub(crate) const BUFFER: [u32; 7] = [15, 30, 60, 120, 180, 300, 600];
pub(crate) const BITRATE: [u32; 8] = [3000, 6000, 12000, 20000, 35000, 50000, 70000, 100000];
const AUDIO_RATES: [AudioBitrate; 3] = [
    AudioBitrate::Kbps160,
    AudioBitrate::Kbps256,
    AudioBitrate::Kbps320,
];
const RETENTION: [u32; 4] = [0, 7, 14, 30];
const BUDGET: [u32; 8] = [0, 5, 10, 25, 50, 100, 250, 500];
const TALK: [u16; 4] = [0, 0xA3, 0xA5, 4];
const UNBOUND_WINDOW: &str = "window:0";

pub(crate) fn encoder_label(value: &str) -> String {
    match value {
        "auto" => "Automatic",
        "software" => "Software",
        "nvenc" => "NVIDIA NVENC",
        "qsv" => "Intel Quick Sync",
        "amf" => "AMD AMF",
        "vaapi" => "VA-API",
        "videotoolbox" => "Apple VideoToolbox",
        other => other,
    }
    .into()
}

impl From<&Settings> for Shortcuts {
    fn from(settings: &Settings) -> Self {
        let [
            (second, alternate_seconds),
            (third, third_seconds),
            (fourth, fourth_seconds),
        ] = settings.alternate_replays();
        Self {
            alternate: second.into(),
            alternate_seconds: alternate_seconds as i32,
            third: third.into(),
            third_seconds: third_seconds as i32,
            fourth: fourth.into(),
            fourth_seconds: fourth_seconds as i32,
            copy_key: settings
                .replay_options
                .as_ref()
                .map(|r| r.copy_key.as_str().into())
                .unwrap_or_default(),
            replay_seconds: settings.replay_seconds as i32,
            replay: settings.save_hotkey.as_str().into(),
            session: settings.session_hotkey.as_str().into(),
            bookmark: settings.bookmark_hotkey.as_str().into(),
            preview: settings
                .preview_hotkey
                .as_deref()
                .unwrap_or_default()
                .into(),
            screenshot: settings
                .screenshot_hotkey
                .as_deref()
                .unwrap_or(DEFAULT_SCREENSHOT_HOTKEY)
                .into(),
        }
    }
}

impl Shortcuts {
    pub(crate) fn set_key(&mut self, row: i32, chord: String) -> bool {
        let key = match row {
            0 => &mut self.replay,
            1 => &mut self.session,
            2 => &mut self.bookmark,
            3 => &mut self.screenshot,
            4 => &mut self.alternate,
            5 => &mut self.third,
            6 => &mut self.fourth,
            7 => &mut self.copy_key,
            8 => &mut self.preview,
            _ => return false,
        };
        *key = chord.into();
        true
    }

    pub(crate) fn apply(&self, settings: &mut Settings) {
        settings.replay_seconds = self.replay_seconds as u32;
        if let Some(p) = &mut settings.preferences {
            p.alternate_key = self.alternate.to_string();
            p.alternate_seconds = self.alternate_seconds as u32;
        }
        if let Some(options) = &mut settings.replay_options {
            options.copy_key = self.copy_key.to_string();
            for (action, (key, seconds)) in options.extra.iter_mut().zip([
                (&self.third, self.third_seconds),
                (&self.fourth, self.fourth_seconds),
            ]) {
                action.key = key.to_string();
                action.seconds = seconds as u32;
            }
        }
        settings.save_hotkey = self.replay.to_string();
        settings.session_hotkey = self.session.to_string();
        settings.bookmark_hotkey = self.bookmark.to_string();
        if let Some(key) = &mut settings.screenshot_hotkey {
            *key = self.screenshot.to_string();
        }
        if let Some(key) = &mut settings.preview_hotkey {
            *key = self.preview.to_string();
        }
    }
}

pub(crate) fn populate_shortcuts(ui: &Dashboard, settings: &Settings, shortcuts: Shortcuts) {
    ui.global::<Store>()
        .set_has_screenshot_support(settings.screenshot_hotkey.is_some());
    ui.global::<Store>()
        .set_has_quick_preview(settings.preview_hotkey.is_some());
    ui.set_saved_shortcuts(shortcuts);
    ui.set_save_keycaps(keycaps(&settings.save_hotkey));
    ui.set_session_keycaps(keycaps(&settings.session_hotkey));
    ui.set_clip_shortcut_display(settings.save_hotkey.as_str().into());
    ui.set_session_shortcut_display(settings.session_hotkey.as_str().into());
}

// A custom choice stays in the dropdown until the form is repopulated, even
// after another value has been submitted or acknowledged by the recorder.
#[derive(Default)]
pub(crate) struct SavedChoices {
    extra_encoder: Option<String>,
    extra_format: Option<VideoFormat>,
    size: (u32, u32),
    fps: u32,
    bitrate_kbps: u32,
    budget_gib: u32,
}

pub(crate) fn populate(ui: &Dashboard, settings: &Settings, sources: &mut Sources) -> SavedChoices {
    let store = ui.global::<Store>();
    store.set_has_discord_game(settings.discord_game.is_some());
    store.set_discord_game(settings.discord_game.unwrap_or(true));
    store.set_has_discord_presence(settings.discord_presence.is_some());
    store.set_discord_presence(settings.discord_presence.unwrap_or(true));
    store.set_has_start_clips_muted(settings.start_clips_muted.is_some());
    store.set_start_clips_muted(settings.start_clips_muted.unwrap_or(false));
    store.set_has_preferences(settings.preferences.is_some());
    store.set_retention_index(
        RETENTION
            .iter()
            .position(|&days| Some(days) == settings.trash_retention_days)
            .map_or(-1, |i| i as i32),
    );
    if let Some(p) = &settings.preferences {
        store.set_storage_folder(
            p.library_folder
                .as_deref()
                .and_then(|v| v.to_str())
                .unwrap_or_default()
                .into(),
        );
        let (index, labels) = options(&BUDGET, p.budget_gib, |limit| match limit {
            0 => "Unlimited".into(),
            _ => format!("{limit} GiB"),
        });
        store.set_budget_options(labels);
        store.set_budget_index(index);
        store.set_include_game_audio(p.game_volume.is_some());
        store.set_game_volume(f32::from(p.game_volume.unwrap_or(100)));
        store.set_talk_index(
            TALK.iter()
                .position(|v| *v == p.talk_key)
                .unwrap_or_default() as i32,
        );
        store.set_audio_track_mode(match p.audio_tracks {
            AudioTracks::Mixed => 0,
            AudioTracks::Separate => 1,
            AudioTracks::PerApplication => 2,
        });
        store.set_audio_devices(ModelRc::new(VecModel::from(
            p.devices
                .iter()
                .map(|d| crate::AudioApp {
                    path: d.name.as_str().into(),
                    name: d.name.as_str().into(),
                    volume: f32::from(d.volume),
                })
                .collect::<Vec<_>>(),
        )));
        store.set_audio_apps(ModelRc::new(VecModel::from(
            p.applications
                .iter()
                .map(|a| crate::AudioApp {
                    path: a.executable.to_string_lossy().as_ref().into(),
                    name: a
                        .executable
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .as_ref()
                        .into(),
                    volume: f32::from(a.volume),
                })
                .collect::<Vec<_>>(),
        )));
    }
    let mut extra_format = None;
    store.set_has_encoding(settings.encoding.is_some());
    if let Some(encoding) = settings.encoding {
        let (index, labels) = options(&FORMATS, encoding.format, |format| match format {
            VideoFormat::H264 => "H.264".into(),
            VideoFormat::Hevc => "HEVC".into(),
            VideoFormat::Av1 => "AV1".into(),
            VideoFormat::HevcHdr => "HEVC · 10-bit HDR".into(),
            VideoFormat::Av1Hdr => "AV1 · 10-bit HDR".into(),
        });
        store.set_format_options(labels);
        store.set_format_index(index);
        extra_format = (index == FORMATS.len() as i32).then_some(encoding.format);
        store.set_profile_index(encoding.performance.into());
        let (index, labels) = options(&AUDIO_RATES, encoding.audio, |rate| {
            format!("{} kbps", rate.kbps())
        });
        store.set_audio_rate_options(labels);
        store.set_audio_rate_index(index);
        store.set_suppress_mic_noise(encoding.suppress_mic_noise);
    }
    store.set_has_recording_options(settings.recording_options.is_some());
    if let Some(options) = settings.recording_options {
        store.set_capture_cursor(options.capture_cursor);
        store.set_system_volume(options.system_volume.into());
        store.set_mic_volume(options.mic_volume.into());
        store.set_mono_mic(options.mono_mic);
        store.set_recording_sounds(options.recording_sounds);
    }
    capture_caption(ui, settings, sources);
    populate_sources(
        ui,
        sources,
        &settings.target,
        &settings.desktop_audio,
        &settings.microphone,
    );
    let (index, labels) = options(&SIZES, (settings.width, settings.height), |(w, h)| {
        format!("{w} × {h}")
    });
    ui.set_size_options(labels);
    ui.set_size_index(index);
    let (index, labels) = options(&FPS, settings.fps, |fps| format!("{fps} FPS"));
    ui.set_fps_options(labels);
    ui.set_fps_index(index);
    store.set_has_replay_options(settings.replay_options.is_some());
    store.set_buffer_seconds(
        settings
            .replay_options
            .as_ref()
            .and_then(|r| r.buffer_seconds)
            .unwrap_or(0) as i32,
    );
    let (index, labels) = options(&BITRATE, settings.bitrate_kbps, |rate| {
        format!("{} Mbps", rate as f64 / 1000.0)
    });
    ui.set_quality_options(labels);
    ui.set_quality_index(index);
    let (index, labels) = options(&ENCODERS, settings.encoder.as_str(), encoder_label);
    store.set_encoder_options(labels);
    ui.set_encoder_index(index);
    SavedChoices {
        extra_encoder: (index == ENCODERS.len() as i32).then(|| settings.encoder.clone()),
        extra_format,
        size: (settings.width, settings.height),
        fps: settings.fps,
        bitrate_kbps: settings.bitrate_kbps,
        budget_gib: settings.preferences.as_ref().map_or(0, |p| p.budget_gib),
    }
}

pub(crate) fn capture_caption(ui: &Dashboard, settings: &Settings, sources: &Sources) {
    let store = ui.global::<Store>();
    ui.set_capture_source(capture_source(&settings.target, &sources.targets).into());
    ui.set_source_is_window(
        settings.target.starts_with("window:")
            || settings.target == "portal:window"
            || settings.target == AUTO_GAME,
    );
    store.set_automatic_game(settings.target == AUTO_GAME);
}

pub(crate) fn update_sources(
    ui: &Dashboard,
    settings: &Settings,
    form_microphone: &str,
    current: &mut Sources,
    sources: Sources,
) {
    let target = picked(&current.targets, ui.get_target_index(), &settings.target);
    let desktop = picked(
        &current.desktop_audio,
        ui.get_system_index(),
        &settings.desktop_audio,
    );
    let mic = picked(&current.microphones, ui.get_mic_index(), form_microphone);
    let store = ui.global::<Store>();
    let pending_mode = (ui.get_target_index() < 0).then(|| store.get_source_mode());
    if store.get_pending_microphones() > 0 {
        // A device refresh can move the requested microphone to another row.
        let requested = current
            .microphones
            .get(store.get_requested_microphone() as usize);
        let index =
            requested.and_then(|mic| sources.microphones.iter().position(|v| v.id == mic.id));
        store.set_requested_microphone(index.map_or(-1, |i| i as i32));
    }
    let names = std::iter::once(SharedString::from("Choose a running app"))
        .chain(
            sources
                .audio_applications
                .iter()
                .map(|app| app.label.as_str().into()),
        )
        .collect::<Vec<_>>();
    ui.global::<Store>()
        .set_playing_apps(ModelRc::new(VecModel::from(names)));
    *current = sources;
    ui.set_capture_source(capture_source(&settings.target, &current.targets).into());
    populate_sources(ui, current, &target, &desktop, &mic);
    if let Some(mode) = pending_mode {
        source_mode(ui, current, mode);
    }
    active_sources(ui, settings, current);
}

pub(crate) fn active_sources(ui: &Dashboard, settings: &Settings, sources: &Sources) {
    let store = ui.global::<Store>();
    let mic = sources
        .microphones
        .iter()
        .position(|v| v.id == settings.microphone);
    store.set_active_microphone(mic.map_or(-1, |i| i as i32));
    let system = sources
        .desktop_audio
        .iter()
        .find(|v| v.id == settings.desktop_audio);
    store.set_active_system_audio(system.map_or("Off", |v| v.label.as_str()).into());
}

pub(crate) fn read(
    ui: &Dashboard,
    mut settings: Settings,
    sources: &Sources,
    saved: &SavedChoices,
) -> Settings {
    use slint::Model;
    let store = ui.global::<Store>();
    if settings.discord_game.is_some() {
        settings.discord_game = Some(store.get_discord_game());
    }
    if settings.discord_presence.is_some() {
        settings.discord_presence = Some(store.get_discord_presence());
    }
    if settings.start_clips_muted.is_some() {
        settings.start_clips_muted = Some(store.get_start_clips_muted());
    }
    if let Some(days) = &mut settings.trash_retention_days {
        *days = choice(&RETENTION, store.get_retention_index(), *days);
    }
    settings.desktop_audio = picked(
        &sources.desktop_audio,
        ui.get_system_index(),
        &settings.desktop_audio,
    );
    if let Some(p) = &mut settings.preferences {
        let path = store.get_storage_folder();
        p.library_folder = (!path.is_empty()).then(|| std::path::PathBuf::from(path.as_str()));
        p.budget_gib = choice(&BUDGET, store.get_budget_index(), saved.budget_gib);
        p.talk_key = choice(&TALK, store.get_talk_index(), p.talk_key);
        p.audio_tracks = match store.get_audio_track_mode() {
            2 if settings.desktop_audio == clipp_protocol::APPLICATION_AUDIO => {
                AudioTracks::PerApplication
            }
            1 | 2 => AudioTracks::Separate,
            _ => AudioTracks::Mixed,
        };
        p.game_volume = store
            .get_include_game_audio()
            .then(|| store.get_game_volume().round() as u8);
        p.applications = store
            .get_audio_apps()
            .iter()
            .map(|app| clipp_protocol::ApplicationAudio {
                executable: app.path.as_str().into(),
                volume: app.volume.round() as u8,
            })
            .collect();
        p.devices = store
            .get_audio_devices()
            .iter()
            .map(|device| clipp_protocol::DeviceAudio {
                name: device.path.as_str().into(),
                volume: device.volume.round() as u8,
            })
            .collect();
    }
    if let Some(encoding) = &mut settings.encoding {
        encoding.format = choice_with_extra(
            &FORMATS,
            saved.extra_format,
            store.get_format_index(),
            encoding.format,
        );
        encoding.performance = store.get_profile_index() == 1;
        encoding.audio = choice(&AUDIO_RATES, store.get_audio_rate_index(), encoding.audio);
        encoding.suppress_mic_noise = store.get_suppress_mic_noise();
    }
    if let Some(options) = &mut settings.recording_options {
        let store = ui.global::<Store>();
        options.capture_cursor = store.get_capture_cursor();
        options.system_volume = store.get_system_volume().round() as u8;
        options.mic_volume = store.get_mic_volume().round() as u8;
        options.mono_mic = store.get_mono_mic();
        options.recording_sounds = store.get_recording_sounds();
    }
    (settings.width, settings.height) = choice(&SIZES, ui.get_size_index(), saved.size);
    settings.fps = choice(&FPS, ui.get_fps_index(), saved.fps);
    if let Some(options) = &mut settings.replay_options {
        let seconds = store.get_buffer_seconds();
        options.buffer_seconds = (seconds != 0).then_some(seconds as u32);
    }
    settings.bitrate_kbps = choice(&BITRATE, ui.get_quality_index(), saved.bitrate_kbps);
    settings.encoder = choice_with_extra(
        &ENCODERS,
        saved.extra_encoder.as_deref(),
        ui.get_encoder_index(),
        settings.encoder.as_str(),
    )
    .into();
    settings.target = picked(&sources.targets, ui.get_target_index(), &settings.target);
    if settings.target == UNBOUND_WINDOW {
        settings.replay_enabled = false;
    }
    settings.microphone = picked(
        &sources.microphones,
        ui.get_mic_index(),
        &settings.microphone,
    );
    settings
}

// Apply just this edit to the current recorder settings. A queued shortcut or replay
// toggle may already have changed another field since the form was displayed.
pub(crate) fn apply_edit(
    current: &mut Settings,
    before: &Settings,
    after: Settings,
) -> anyhow::Result<()> {
    // Never rebase an edit onto the previous display if selecting a window
    // failed. An explicit new source selection can still correct that failure.
    anyhow::ensure!(
        current.target == before.target || before.target != after.target,
        "The capture source changed. Check the selected source and try again"
    );
    macro_rules! copy_changes {
        ($current:ident, $before:ident, $after:ident; $($field:ident),+) => {
            $(if $before.$field != $after.$field { $current.$field = $after.$field; })+
        }
    }
    copy_changes!(current, before, after; target, width, height, fps, bitrate_kbps,
        encoder, desktop_audio, microphone, replay_enabled, discord_presence, discord_game, start_clips_muted, playback_volume, theme, dashboard_hardware_acceleration, trash_retention_days);
    if let (Some(c), Some(b), Some(a)) = (
        &mut current.replay_options,
        &before.replay_options,
        after.replay_options,
    ) {
        copy_changes!(c, b, a; buffer_seconds);
    }
    if let (Some(c), Some(b), Some(a)) = (&mut current.encoding, &before.encoding, after.encoding) {
        copy_changes!(c, b, a; format, performance, audio, suppress_mic_noise);
    }
    if let (Some(c), Some(b), Some(a)) = (
        &mut current.preferences,
        &before.preferences,
        after.preferences,
    ) {
        copy_changes!(c, b, a; library_folder, budget_gib, applications, devices,
            game_volume, talk_key, audio_tracks);
    }
    if let (Some(c), Some(b), Some(a)) = (
        &mut current.recording_options,
        &before.recording_options,
        after.recording_options,
    ) {
        copy_changes!(c, b, a; capture_cursor, system_volume, mic_volume, mono_mic, recording_sounds);
    }
    if current.target == UNBOUND_WINDOW {
        current.replay_enabled = false;
    }
    Ok(())
}

fn mode(c: &Choice) -> i32 {
    if c.id.starts_with("display:") {
        0
    } else if c.id == AUTO_GAME || c.label.starts_with("Game · ") {
        1
    } else {
        2
    }
}

pub(crate) fn confirmed_target(ui: &Dashboard, sources: &Sources, target: &str) -> bool {
    target != UNBOUND_WINDOW
        && sources
            .targets
            .get(ui.get_target_index() as usize)
            .is_some_and(|choice| {
                choice.id == target && mode(choice) == ui.global::<Store>().get_source_mode()
            })
}

pub(crate) fn source_mode(ui: &Dashboard, sources: &Sources, selected: i32) {
    let store = ui.global::<Store>();
    let (indices, labels): (Vec<i32>, Vec<SharedString>) = sources
        .targets
        .iter()
        .enumerate()
        .filter(|(_, c)| mode(c) == selected)
        .map(|(i, c)| {
            (
                i as i32,
                c.label.strip_prefix("Game · ").unwrap_or(&c.label).into(),
            )
        })
        .unzip();
    // Reselecting a mode keeps its current target. Entering Window must
    // prefer the disarmed choice over whichever window happens to be first.
    let current = ui.get_target_index();
    let index = indices
        .iter()
        .position(|&i| i == current)
        .or_else(|| {
            indices
                .iter()
                .position(|&i| sources.targets[i as usize].id == UNBOUND_WINDOW)
        })
        .unwrap_or_default();
    ui.set_target_index(indices.get(index).copied().unwrap_or(-1));
    store.set_source_mode(selected);
    store.set_mode_index(if indices.is_empty() { -1 } else { index as i32 });
    store.set_mode_indices(ModelRc::new(VecModel::from(indices)));
    store.set_mode_targets(ModelRc::new(VecModel::from(labels)));
}

fn populate_sources(ui: &Dashboard, sources: &mut Sources, target: &str, desktop: &str, mic: &str) {
    let portal = sources.targets.iter().any(|c| c.id == "portal:window");
    ui.global::<Store>().set_portal_capture(portal);
    // The recorder can advertise game detection before the initial list arrives.
    if !portal
        && ui.global::<Store>().get_supports_games()
        && !sources.targets.iter().any(|c| c.id == AUTO_GAME)
    {
        sources.targets.push(Choice {
            id: AUTO_GAME.into(),
            label: "Automatically detect a game".into(),
        });
    }
    // When mode changes save immediately, don't arm the first window in the list.
    if !portal
        && (REQUIRE_WINDOW_SELECTION
            || target == UNBOUND_WINDOW
            || !sources.targets.iter().any(|c| mode(c) == 2))
        && !sources.targets.iter().any(|c| c.id == UNBOUND_WINDOW)
    {
        sources.targets.push(Choice {
            id: UNBOUND_WINDOW.into(),
            label: "Choose a window".into(),
        });
    }
    let (index, options) = source_options(&mut sources.targets, target, "Current target");
    ui.set_target_options(options);
    ui.set_target_index(index);
    source_mode(ui, sources, mode(&sources.targets[index as usize]));
    ui.global::<Store>().set_app_audio_index(
        sources
            .desktop_audio
            .iter()
            .position(|choice| {
                choice.id == clipp_protocol::APPLICATION_AUDIO
                    && choice.label != "Current system audio"
            })
            .map_or(-1, |i| i as i32),
    );
    let (index, options) =
        source_options(&mut sources.desktop_audio, desktop, "Current system audio");
    ui.set_system_options(options);
    ui.set_system_index(index);
    let devices = std::iter::once(SharedString::from("Choose an output device"))
        .chain(output_devices(sources).map(|device| device.label.as_str().into()))
        .collect::<Vec<_>>();
    ui.global::<Store>()
        .set_output_devices(ModelRc::new(VecModel::from(devices)));
    let (index, options) = source_options(&mut sources.microphones, mic, "Current microphone");
    ui.set_mic_options(options);
    ui.set_mic_index(index);
}

/// Named output endpoints that can be recorded beside the system audio.
/// Only the Windows recorder captures more than one output device.
pub(crate) fn output_devices(sources: &Sources) -> impl Iterator<Item = &Choice> {
    sources.desktop_audio.iter().filter(|choice| {
        cfg!(windows)
            && !matches!(
                choice.id.as_str(),
                "" | "default" | clipp_protocol::APPLICATION_AUDIO
            )
            && choice.label != "Current system audio"
    })
}

fn choice<T: Copy>(values: &[T], index: i32, prior: T) -> T {
    values.get(index as usize).copied().unwrap_or(prior)
}

fn choice_with_extra<T: Copy>(values: &[T], extra: Option<T>, index: i32, prior: T) -> T {
    values
        .iter()
        .copied()
        .chain(extra)
        .nth(index as usize)
        .unwrap_or(prior)
}

fn capture_source(target: &str, sources: &[Choice]) -> String {
    if sources.iter().any(|c| c.id == "portal:window") {
        return if target == "portal:window" {
            "Shared window"
        } else {
            "Shared display"
        }
        .into();
    }
    if let Some(id) = target.strip_prefix("display:") {
        if let Ok(index) = id.parse::<u32>() {
            return format!("Display {}", u64::from(index) + 1);
        }
        return sources
            .iter()
            .filter(|s| s.id.starts_with("display:") && s.label != "Current target")
            .position(|s| s.id == target)
            .map_or_else(
                || "Choose a display".into(),
                |index| format!("Display {}", index + 1),
            );
    }
    if target == AUTO_GAME {
        return "Waiting for a game".into();
    }
    if target == UNBOUND_WINDOW {
        return "Choose a window".into();
    }
    sources
        .iter()
        .find(|source| source.id == target && source.label != "Current target")
        .map_or_else(|| "Selected window".into(), |source| source.label.clone())
}

fn keycaps(shortcut: &str) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        shortcut
            .split('+')
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(|key| match key.to_ascii_uppercase().as_str() {
                "CONTROL" => "CTRL".into(),
                key if key.len() > 3 && key.starts_with('F') => {
                    format!("F{}", key[1..].trim_start_matches('0')).into()
                }
                key => key.into(),
            })
            .collect::<Vec<_>>(),
    ))
}

fn picked(values: &[Choice], index: i32, prior: &str) -> String {
    values
        .get(index as usize)
        .map(|choice| choice.id.as_str())
        .unwrap_or(prior)
        .to_owned()
}

fn options<T: Copy + PartialEq>(
    values: &[T],
    current: T,
    label: impl Fn(T) -> String,
) -> (i32, ModelRc<SharedString>) {
    let mut labels: Vec<SharedString> = values.iter().map(|value| label(*value).into()).collect();
    let index = values
        .iter()
        .position(|value| *value == current)
        .unwrap_or_else(|| {
            labels.push(label(current).into());
            values.len()
        });
    (index as i32, ModelRc::new(VecModel::from(labels)))
}

fn source_options(
    values: &mut Vec<Choice>,
    selected: &str,
    fallback: &str,
) -> (i32, ModelRc<SharedString>) {
    let index = values
        .iter()
        .position(|value| value.id == selected)
        .unwrap_or_else(|| {
            values.push(Choice {
                id: selected.into(),
                label: fallback.into(),
            });
            values.len() - 1
        });
    let labels: Vec<SharedString> = values
        .iter()
        .map(|value| value.label.as_str().into())
        .collect();
    (index as i32, ModelRc::new(VecModel::from(labels)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn entering_window_mode_never_arms_the_first_available_window() -> anyhow::Result<()> {
        let ui = crate::test_dashboard()?;
        let desktop = Settings {
            target: "display:0".into(),
            replay_enabled: true,
            ..Default::default()
        };
        let mut sources = Sources {
            targets: [("window:10", "First"), ("window:20", "Second")]
                .map(|(id, label)| Choice {
                    id: id.into(),
                    label: label.into(),
                })
                .into(),
            ..Default::default()
        };
        let choices = populate(&ui, &desktop, &mut sources);
        source_mode(&ui, &sources, 2);
        let pending = read(&ui, desktop, &sources, &choices);
        assert_eq!(pending.target, UNBOUND_WINDOW);
        assert!(!pending.replay_enabled);
        assert!(!confirmed_target(&ui, &sources, UNBOUND_WINDOW));

        ui.set_target_index(1);
        source_mode(&ui, &sources, 2);
        assert!(confirmed_target(&ui, &sources, "window:20"));
        let selected = read(&ui, pending, &sources, &choices);
        assert_eq!(selected.target, "window:20");
        assert!(!selected.replay_enabled);
        Ok(())
    }

    #[test]
    fn a_queued_replay_toggle_cannot_enable_the_previous_display() {
        let before = Settings {
            target: "window:27".into(),
            replay_enabled: false,
            ..Default::default()
        };
        let mut current = Settings {
            target: "display:0".into(),
            ..before.clone()
        };
        let mut edit = before.clone();
        edit.replay_enabled = true;
        assert!(apply_edit(&mut current, &before, edit).is_err());
        assert_eq!(current.target, "display:0");
        assert!(!current.replay_enabled);
    }

    #[test]
    fn queued_format_change_preserves_new_audio_preferences() {
        let before = Settings {
            encoding: Some(Default::default()),
            ..Default::default()
        };
        let mut edit = before.clone();
        edit.encoding.as_mut().unwrap().format = VideoFormat::HevcHdr;
        let mut current = before.clone();
        current.encoding.as_mut().unwrap().audio = AudioBitrate::Kbps320;
        current.encoding.as_mut().unwrap().suppress_mic_noise = true;
        apply_edit(&mut current, &before, edit).unwrap();
        let encoding = current.encoding.unwrap();
        assert_eq!(encoding.format, VideoFormat::HevcHdr);
        assert_eq!(encoding.audio, AudioBitrate::Kbps320);
        assert!(encoding.suppress_mic_noise);
    }

    #[test]
    fn game_sharing_edits_do_not_reenable_presence() {
        let before = Settings {
            discord_game: Some(false),
            discord_presence: Some(true),
            ..Default::default()
        };
        let mut current = before.clone();
        current.discord_presence = Some(false);
        let mut edit = before.clone();
        edit.discord_game = Some(true);
        apply_edit(&mut current, &before, edit).unwrap();
        assert_eq!(current.discord_presence, Some(false));
        assert_eq!(current.discord_game, Some(true));
    }

    #[test]
    fn disabling_discord_preserves_a_concurrent_replay_change() {
        let before = Settings {
            discord_presence: Some(true),
            ..Default::default()
        };
        let mut current = before.clone();
        current.replay_enabled = true;
        let mut edit = before.clone();
        edit.discord_presence = Some(false);
        apply_edit(&mut current, &before, edit).unwrap();
        assert!(current.replay_enabled);
        assert_eq!(current.discord_presence, Some(false));
    }

    #[test]
    fn saving_volume_preserves_changes_made_while_the_edit_was_queued() {
        let before = Settings {
            recording_options: Some(Default::default()),
            ..Default::default()
        };
        let mut edit = before.clone();
        edit.recording_options.as_mut().unwrap().system_volume = 35;
        let mut current = before.clone();
        current.replay_enabled = !before.replay_enabled;
        current.session_hotkey = "F23".into();
        current.recording_options.as_mut().unwrap().mic_volume = 15;
        apply_edit(&mut current, &before, edit).unwrap();
        let options = current.recording_options.unwrap();
        assert_eq!((options.system_volume, options.mic_volume), (35, 15));
        assert_eq!(current.session_hotkey, "F23");
        assert_ne!(current.replay_enabled, before.replay_enabled);
    }

    #[test]
    fn custom_choices_survive_unrelated_edits_before_source_discovery() -> anyhow::Result<()> {
        use slint::Model;
        let ui = crate::test_dashboard()?;
        let store = ui.global::<Store>();
        let mut sources = Sources::default();
        let base = Settings {
            fps: 25,
            width: 1440,
            height: 900,
            bitrate_kbps: 9000,
            replay_seconds: 50,
            desktop_audio: clipp_protocol::APPLICATION_AUDIO.into(),
            preferences: Some(clipp_protocol::Preferences {
                audio_tracks: AudioTracks::PerApplication,
                game_volume: Some(40),
                budget_gib: 42,
                alternate_seconds: 45,
                alternate_key: "F9".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        base.validate()?;
        let saved = populate(&ui, &base, &mut sources);
        assert_eq!(
            store
                .get_budget_options()
                .row_data(store.get_budget_index() as usize)
                .unwrap(),
            "42 GiB"
        );
        assert_eq!(Shortcuts::from(&base).alternate_seconds, 45);
        ui.set_fps_index(-1);
        assert_eq!(read(&ui, base.clone(), &sources, &saved).fps, base.fps);
        ui.set_fps_index(0);
        let updated = read(&ui, base.clone(), &sources, &saved);
        assert_eq!(updated.fps, 24);
        assert_eq!(updated.preferences, base.preferences);
        store.set_budget_index(0);
        ui.set_size_index(0);
        ui.set_quality_index(0);
        let chosen = read(&ui, updated, &sources, &saved);
        let prefs = chosen.preferences.as_ref().unwrap();
        assert_eq!((prefs.budget_gib, prefs.alternate_seconds), (0, 45));
        store.set_budget_index(BUDGET.len() as i32);
        ui.set_size_index(SIZES.len() as i32);
        ui.set_fps_index(FPS.len() as i32);
        ui.set_quality_index(BITRATE.len() as i32);
        assert_eq!(read(&ui, chosen, &sources, &saved), base);
        Ok(())
    }

    #[test]
    fn editing_one_shortcut_preserves_other_saved_values_verbatim() {
        let original = Settings {
            save_hotkey: "control + alt + F0008".into(),
            preview_hotkey: Some("Ctrl+Alt+P".into()),
            bookmark_hotkey: String::new(),
            fps: 25,
            ..Settings::default()
        };
        let mut shortcuts = Shortcuts::from(&original);
        shortcuts.session = "Win+5".into();
        let mut updated = original.clone();
        shortcuts.apply(&mut updated);
        assert_eq!(
            updated,
            Settings {
                session_hotkey: "Win+5".into(),
                ..original
            }
        );
    }

    #[test]
    fn preview_shortcut_can_be_set_and_cleared_on_supported_recorders() {
        let mut settings = Settings::default();
        let mut shortcuts = Shortcuts::from(&settings);
        shortcuts.preview = "Ctrl+Alt+P".into();
        shortcuts.apply(&mut settings);
        assert_eq!(settings.preview_hotkey, None);
        settings.preview_hotkey = Some(String::new());
        shortcuts.apply(&mut settings);
        assert_eq!(Shortcuts::from(&settings).preview, "Ctrl+Alt+P");
        Shortcuts::from(&Settings::default()).apply(&mut settings);
        assert_eq!(settings.preview_hotkey.as_deref(), Some(""));
    }

    #[test]
    fn named_display_caption_follows_the_current_picker_order() {
        let mut displays = ["display:x11:QQ", "display:x11:Qg"].map(|id| Choice {
            id: id.into(),
            label: "Monitor".into(),
        });
        let selected = displays[0].id.clone();
        assert_eq!(capture_source(&selected, &displays), "Display 1");
        displays.reverse();
        assert_eq!(capture_source(&selected, &displays), "Display 2");
        displays[1].label = "Current target".into();
        assert_eq!(capture_source(&selected, &displays), "Choose a display");
    }

    #[test]
    fn caption_uses_saved_target_and_normalized_shortcut() {
        use slint::Model;
        let windows = [Choice {
            id: "window:27".into(),
            label: "Freedoom".into(),
        }];
        assert_eq!(capture_source("display:1", &windows), "Display 2");
        assert_eq!(capture_source("window:27", &windows), "Freedoom");
        assert_eq!(capture_source("window:0", &windows), "Choose a window");
        let chord = keycaps("control + Alt + F0008");
        assert_eq!(chord.iter().collect::<Vec<_>>(), ["CTRL", "ALT", "F8"]);
        assert_eq!(keycaps("").row_count(), 0);
    }
}
