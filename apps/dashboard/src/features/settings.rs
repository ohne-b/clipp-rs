use crate::{Dashboard, Shortcuts, Store};
use clipp_protocol::{Choice, DEFAULT_SCREENSHOT_HOTKEY, Settings, Sources};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

const SIZES: [(u32, u32); 6] = [
    (640, 360),
    (854, 480),
    (1280, 720),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];
const FPS: [u32; 4] = [24, 30, 60, 120];
const BUFFER: [u32; 6] = [15, 30, 60, 120, 180, 300];
const BITRATE: [u32; 5] = [3000, 6000, 12000, 20000, 35000];
const ENCODERS: [&str; 5] = ["auto", "software", "nvenc", "qsv", "amf"];

impl From<&Settings> for Shortcuts {
    fn from(settings: &Settings) -> Self {
        Self {
            replay: settings.save_hotkey.as_str().into(),
            session: settings.session_hotkey.as_str().into(),
            bookmark: settings.bookmark_hotkey.as_str().into(),
            screenshot: settings
                .screenshot_hotkey
                .as_deref()
                .unwrap_or(DEFAULT_SCREENSHOT_HOTKEY)
                .into(),
        }
    }
}

impl Shortcuts {
    pub(crate) fn apply(&self, settings: &mut Settings) {
        settings.save_hotkey = self.replay.to_string();
        settings.session_hotkey = self.session.to_string();
        settings.bookmark_hotkey = self.bookmark.to_string();
        if let Some(key) = &mut settings.screenshot_hotkey {
            *key = self.screenshot.to_string();
        }
    }
}

pub(crate) fn populate_shortcuts(ui: &Dashboard, settings: &Settings, shortcuts: Shortcuts) {
    ui.global::<Store>()
        .set_has_screenshot_support(settings.screenshot_hotkey.is_some());
    ui.set_saved_shortcuts(shortcuts);
    ui.set_save_keycaps(keycaps(&settings.save_hotkey));
    ui.set_session_keycaps(keycaps(&settings.session_hotkey));
    ui.set_clip_shortcut_display(settings.save_hotkey.as_str().into());
    ui.set_session_shortcut_display(settings.session_hotkey.as_str().into());
}

pub(crate) fn populate(ui: &Dashboard, settings: &Settings, sources: &mut Sources) {
    let store = ui.global::<Store>();
    store.set_has_recording_options(settings.recording_options.is_some());
    if let Some(options) = settings.recording_options {
        store.set_capture_cursor(options.capture_cursor);
        store.set_system_volume(options.system_volume.into());
        store.set_mic_volume(options.mic_volume.into());
        store.set_mono_mic(options.mono_mic);
        store.set_recording_sounds(options.recording_sounds);
    }
    ui.set_capture_source(capture_source(&settings.target, &sources.targets).into());
    ui.set_source_is_window(settings.target.starts_with("window:"));
    ui.set_replay_duration(settings.replay_seconds as i32);
    store.set_recording_quality(format!("{}p · {} FPS", settings.height, settings.fps).into());
    populate_sources(
        ui,
        sources,
        &settings.target,
        &settings.desktop_audio,
        &settings.microphone,
    );
    active_sources(ui, settings, sources);
    let (index, labels) = options(&SIZES, (settings.width, settings.height), |(w, h)| {
        format!("{w} × {h}")
    });
    ui.set_size_options(labels);
    ui.set_size_index(index);
    let (index, labels) = options(&FPS, settings.fps, |fps| format!("{fps} FPS"));
    ui.set_fps_options(labels);
    ui.set_fps_index(index);
    let (index, labels) = options(&BUFFER, settings.replay_seconds, |seconds| {
        format!("{seconds} seconds")
    });
    ui.set_buffer_options(labels);
    ui.set_buffer_index(index);
    let (index, labels) = options(&BITRATE, settings.bitrate_kbps, |rate| {
        format!("{} Mbps", rate as f64 / 1000.0)
    });
    ui.set_quality_options(labels);
    ui.set_quality_index(index);
    ui.set_encoder_index(
        ENCODERS
            .iter()
            .position(|encoder| *encoder == settings.encoder)
            .unwrap_or_default() as i32,
    );
}

pub(crate) fn update_sources(
    ui: &Dashboard,
    settings: &Settings,
    current: &mut Sources,
    sources: Sources,
) {
    let target = picked(&current.targets, ui.get_target_index(), &settings.target);
    let desktop = picked(
        &current.desktop_audio,
        ui.get_system_index(),
        &settings.desktop_audio,
    );
    let mic = picked(
        &current.microphones,
        ui.get_mic_index(),
        &settings.microphone,
    );
    *current = sources;
    ui.set_capture_source(capture_source(&settings.target, &current.targets).into());
    populate_sources(ui, current, &target, &desktop, &mic);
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

pub(crate) fn read(ui: &Dashboard, mut settings: Settings, sources: &Sources) -> Settings {
    if let Some(options) = &mut settings.recording_options {
        let store = ui.global::<Store>();
        options.capture_cursor = store.get_capture_cursor();
        options.system_volume = store.get_system_volume().round() as u8;
        options.mic_volume = store.get_mic_volume().round() as u8;
        options.mono_mic = store.get_mono_mic();
        options.recording_sounds = store.get_recording_sounds();
    }
    (settings.width, settings.height) = choice(
        &SIZES,
        ui.get_size_index(),
        (settings.width, settings.height),
    );
    settings.fps = choice(&FPS, ui.get_fps_index(), settings.fps);
    settings.replay_seconds = choice(&BUFFER, ui.get_buffer_index(), settings.replay_seconds);
    settings.bitrate_kbps = choice(&BITRATE, ui.get_quality_index(), settings.bitrate_kbps);
    settings.encoder = choice(&ENCODERS, ui.get_encoder_index(), settings.encoder.as_str()).into();
    settings.target = picked(&sources.targets, ui.get_target_index(), &settings.target);
    settings.desktop_audio = picked(
        &sources.desktop_audio,
        ui.get_system_index(),
        &settings.desktop_audio,
    );
    settings.microphone = picked(
        &sources.microphones,
        ui.get_mic_index(),
        &settings.microphone,
    );
    settings
}

fn populate_sources(ui: &Dashboard, sources: &mut Sources, target: &str, desktop: &str, mic: &str) {
    let (index, options) = source_options(&mut sources.targets, target, "Current target");
    ui.set_target_options(options);
    ui.set_target_index(index);
    let (index, options) =
        source_options(&mut sources.desktop_audio, desktop, "Current system audio");
    ui.set_system_options(options);
    ui.set_system_index(index);
    let (index, options) = source_options(&mut sources.microphones, mic, "Current microphone");
    ui.set_mic_options(options);
    ui.set_mic_index(index);
}

fn choice<T: Copy>(values: &[T], index: i32, prior: T) -> T {
    values.get(index as usize).copied().unwrap_or(prior)
}

fn capture_source(target: &str, sources: &[Choice]) -> String {
    if let Some(index) = target
        .strip_prefix("display:")
        .and_then(|n| n.parse::<u32>().ok())
    {
        return format!("Display {}", u64::from(index) + 1);
    }
    if target == "window:0" {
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
                "CTRL" | "CONTROL" => "Ctrl".into(),
                "ALT" => "Alt".into(),
                "WIN" => "Win".into(),
                "SHIFT" => "Shift".into(),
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

    #[test]
    fn preserves_non_preset_recording_values() {
        assert_eq!(choice(&FPS, -1, 25), 25);
        assert_eq!(choice(&FPS, 0, 25), 24);
    }

    #[test]
    fn editing_one_shortcut_preserves_other_saved_values_verbatim() {
        let original = Settings {
            save_hotkey: "control + alt + F0008".into(),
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
        assert_eq!(chord.iter().collect::<Vec<_>>(), ["Ctrl", "Alt", "F8"]);
        assert_eq!(keycaps("").row_count(), 0);
    }
}
