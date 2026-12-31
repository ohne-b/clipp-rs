use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppTheme {
    #[default]
    Default,
    OhneB,
    Oled,
}

pub const AUTO_GAME: &str = "game:auto";
pub const MAX_REPLAY_SECONDS: u32 = 600;
const DEFAULT_EXTRA_SECONDS: [u32; 2] = [300, 600];
pub const DEFAULT_SCREENSHOT_HOTKEY: &str = "F7";

#[cfg(target_os = "macos")]
const SESSION_HOTKEY: &str = "Option+F7";
#[cfg(not(target_os = "macos"))]
const SESSION_HOTKEY: &str = "Alt+F7";

// Keep legacy encoder names readable when opening saved v1 settings.
const ENCODERS: &[&str] = &[
    "auto",
    "nvenc",
    "software",
    "qsv",
    "amf",
    #[cfg(target_os = "linux")]
    "vaapi",
    #[cfg(target_os = "macos")]
    "videotoolbox",
];

fn valid_target(target: &str) -> bool {
    match target {
        AUTO_GAME => true,
        #[cfg(target_os = "linux")]
        "portal:window" => true,
        #[cfg(target_os = "linux")]
        _ if let Some(name) = target.strip_prefix("display:x11:") => {
            (1..=1024).contains(&name.len())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        }
        #[cfg(target_os = "macos")]
        _ if let Some(id) = target.strip_prefix("display:mac:") => {
            id.len() == 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }
        _ => target.split_once(':').is_some_and(|(kind, id)| {
            matches!(kind, "window" | "display") && id.parse::<u64>().is_ok()
        }),
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct RecordingOptions {
    pub capture_cursor: bool,
    pub system_volume: u8,
    pub mic_volume: u8,
    pub mono_mic: bool,
    pub recording_sounds: bool,
}

impl Default for RecordingOptions {
    fn default() -> Self {
        Self {
            capture_cursor: true,
            system_volume: 100,
            mic_volume: 100,
            mono_mic: false,
            recording_sounds: false,
        }
    }
}

impl RecordingOptions {
    pub fn same_capture(self, other: Self) -> bool {
        Self {
            recording_sounds: other.recording_sounds,
            ..self
        } == other
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayShortcut {
    pub key: String,
    pub seconds: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReplayOptions {
    /// An optional minimum. Bound actions can always extend the buffer.
    pub buffer_seconds: Option<u32>,
    // The first two shortcuts keep their original settings and wire format.
    pub extra: [ReplayShortcut; 2],
    #[serde(skip_serializing_if = "String::is_empty")]
    pub copy_key: String,
}

impl Default for ReplayOptions {
    fn default() -> Self {
        Self {
            buffer_seconds: None,
            copy_key: String::new(),
            extra: DEFAULT_EXTRA_SECONDS.map(|seconds| ReplayShortcut {
                key: String::new(),
                seconds,
            }),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub library_folder: Option<std::path::PathBuf>,
    pub budget_gib: u32,
    pub alternate_key: String,
    pub alternate_seconds: u32,
    pub applications: Vec<ApplicationAudio>,
    /// Output endpoints recorded in addition to `Settings::desktop_audio`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<DeviceAudio>,
    pub game_volume: Option<u8>,
    pub talk_key: u16,
    #[serde(rename = "separate_tracks")]
    pub audio_tracks: AudioTracks,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioTracks {
    #[default]
    Mixed,
    Separate,
    PerApplication,
}

// Keep the original boolean on disk and over IPC for the two existing modes.
impl Serialize for AudioTracks {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Mixed => serializer.serialize_bool(false),
            Self::Separate => serializer.serialize_bool(true),
            Self::PerApplication => serializer.serialize_str("per_application"),
        }
    }
}

impl<'de> Deserialize<'de> for AudioTracks {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(deserializer)? {
            serde_json::Value::Bool(false) => Ok(Self::Mixed),
            serde_json::Value::Bool(true) => Ok(Self::Separate),
            serde_json::Value::String(s) if s == "per_application" => Ok(Self::PerApplication),
            _ => Err(serde::de::Error::custom("Invalid audio track mode")),
        }
    }
}

pub const MAX_AUDIO_APPLICATIONS: usize = 8;
pub const MAX_AUDIO_DEVICES: usize = 8;
// The mix, then either game and microphone with each application, or system
// and microphone with each additional device.
pub const MAX_AUDIO_TRACKS: usize = MAX_AUDIO_APPLICATIONS + 3;
const _: () = assert!(MAX_AUDIO_DEVICES + 3 <= MAX_AUDIO_TRACKS);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationAudio {
    pub executable: std::path::PathBuf,
    pub volume: u8,
}

/// A named output endpoint, such as one channel of a hardware or virtual mixer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceAudio {
    pub name: String,
    pub volume: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub game_presets: Vec<crate::GamePreset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferences: Option<Preferences>,
    pub target: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub bitrate_kbps: u32,
    pub replay_seconds: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_options: Option<ReplayOptions>,
    pub encoder: String,
    pub desktop_audio: String,
    pub microphone: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_options: Option<RecordingOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoding: Option<crate::Encoding>,
    pub replay_enabled: bool,
    pub save_hotkey: String,
    pub session_hotkey: String,
    pub bookmark_hotkey: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screenshot_hotkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_hotkey: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discord_presence: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discord_game: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_clips_muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_volume: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<AppTheme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dashboard_hardware_acceleration: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trash_retention_days: Option<u32>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            game_presets: Vec::new(),
            preferences: None,
            target: "display:0".into(),
            fps: 60,
            width: 1920,
            height: 1080,
            bitrate_kbps: 20000,
            replay_seconds: 30,
            replay_options: None,
            encoder: "auto".into(),
            desktop_audio: "default".into(),
            microphone: String::new(),
            recording_options: None,
            encoding: None,
            replay_enabled: false,
            save_hotkey: "F8".into(),
            session_hotkey: SESSION_HOTKEY.into(),
            bookmark_hotkey: "F8".into(),
            screenshot_hotkey: None,
            preview_hotkey: None,
            discord_presence: None,
            discord_game: None,
            start_clips_muted: None,
            playback_volume: None,
            theme: None,
            dashboard_hardware_acceleration: None,
            trash_retention_days: None,
        }
    }
}
impl Settings {
    pub fn alternate_replays(&self) -> [(&str, u32); 3] {
        // Legacy settings use zero when a second length was never chosen.
        let second = self
            .preferences
            .as_ref()
            .filter(|p| p.alternate_seconds > 0)
            .map_or(("", 120), |p| {
                (p.alternate_key.as_str(), p.alternate_seconds)
            });
        let [third, fourth] =
            self.replay_options
                .as_ref()
                .map_or(DEFAULT_EXTRA_SECONDS.map(|s| ("", s)), |r| {
                    r.extra
                        .each_ref()
                        .map(|action| (action.key.as_str(), action.seconds))
                });
        [second, third, fourth]
    }

    pub fn replay_buffer_seconds(&self) -> u32 {
        self.replay_buffer_for(self.replay_seconds)
    }

    pub fn replay_buffer_for(&self, primary: u32) -> u32 {
        let minimum = self
            .replay_options
            .as_ref()
            .and_then(|r| r.buffer_seconds)
            .unwrap_or(0);
        self.alternate_replays()
            .into_iter()
            .filter(|(key, _)| !key.trim().is_empty())
            .fold(primary.max(minimum), |length, (_, seconds)| {
                length.max(seconds)
            })
    }

    /// Additional output devices for this run, with their saved positions.
    /// Application capture replaces device capture, and a preset can select
    /// one of these devices as system audio. It is then recorded once.
    pub fn output_devices(&self) -> impl Iterator<Item = (usize, &DeviceAudio)> {
        let devices = self
            .preferences
            .as_ref()
            .filter(|_| cfg!(windows) && self.desktop_audio != crate::APPLICATION_AUDIO)
            .map_or(&[][..], |p| &p.devices);
        devices
            .iter()
            .enumerate()
            .filter(|(_, d)| d.name != self.desktop_audio)
    }

    pub fn retention_days(&self) -> u32 {
        self.trash_retention_days.unwrap_or(30)
    }

    pub fn preset_for(&self, exe: Option<&std::path::Path>) -> Option<&crate::GamePreset> {
        if self.game_presets.is_empty() {
            return None;
        }
        let key = crate::executable_key(exe?);
        self.game_presets
            .iter()
            .find(|p| crate::executable_key(&p.executable) == key)
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
        ensure!(
            matches!(self.retention_days(), 0 | 7 | 14 | 30),
            "Invalid Trash retention period"
        );
        ensure!(
            self.game_presets.len() <= 32,
            "You can save up to 32 game presets"
        );
        let mut games = std::collections::BTreeSet::new();
        for preset in &self.game_presets {
            preset.validate()?;
            ensure!(
                games.insert(crate::executable_key(&preset.executable)),
                "A preset already exists for that executable"
            );
        }
        if let Some(p) = &self.preferences {
            let local = |path: &std::path::Path| {
                crate::local_path(path)
                    && path.to_string_lossy().len() <= 1024
                    && !path
                        .components()
                        .any(|c| c == std::path::Component::ParentDir)
            };
            ensure!(
                p.library_folder.as_deref().is_none_or(local),
                "Choose a local library folder"
            );
            ensure!(p.budget_gib <= 8192, "Storage limit exceeds 8192 GiB");
            ensure!(
                p.game_volume.is_none_or(|v| v <= 100)
                    && p.applications.len() <= MAX_AUDIO_APPLICATIONS
                    && matches!(p.talk_key, 0 | 0xA3 | 0xA5 | 0x04),
                "Invalid audio settings"
            );
            let mut keys = std::collections::BTreeSet::new();
            for a in &p.applications {
                ensure!(
                    local(&a.executable)
                        && crate::executable_path(&a.executable)
                        && keys.insert(crate::executable_key(&a.executable))
                        && a.volume <= 100,
                    "Choose distinct local audio applications with levels from 0 to 100"
                );
            }
            ensure!(
                p.devices.len() <= MAX_AUDIO_DEVICES,
                "Remove an output device before adding another"
            );
            let mut names = std::collections::BTreeSet::new();
            for d in &p.devices {
                ensure!(
                    !d.name.trim().is_empty()
                        && d.name.len() <= 1024
                        && !d.name.contains(char::is_control)
                        && !matches!(d.name.as_str(), "default" | crate::APPLICATION_AUDIO)
                        && names.insert(d.name.as_str())
                        && d.volume <= 100,
                    "Choose distinct output devices with levels from 0 to 100"
                );
            }
            ensure!(
                p.alternate_key.len() <= 64
                    && !p.alternate_key.contains('\0')
                    && p.alternate_seconds <= MAX_REPLAY_SECONDS
                    && (p.alternate_key.is_empty() || p.alternate_seconds > 0),
                "Choose a valid second replay length"
            );
        }
        ensure!(
            self.playback_volume.is_none_or(|volume| volume <= 100),
            "Playback volume must be between 0 and 100 percent"
        );
        if let Some(options) = self.recording_options {
            ensure!(
                options.system_volume <= 100 && options.mic_volume <= 100,
                "Recording levels must be between 0 and 100 percent"
            );
        }
        ensure!(
            (128..=3840).contains(&self.width)
                && (128..=2160).contains(&self.height)
                && self.width.is_multiple_of(2)
                && self.height.is_multiple_of(2),
            "Use even dimensions between 128×128 and 3840×2160"
        );
        ensure!((1..=120).contains(&self.fps), "Frame rate must be 1–120");
        ensure!(
            (500..=100000).contains(&self.bitrate_kbps),
            "Bitrate must be 500–100000 kb/s"
        );
        ensure!(
            (1..=MAX_REPLAY_SECONDS).contains(&self.replay_seconds),
            "Replay length must be 1–{MAX_REPLAY_SECONDS} seconds"
        );
        if let Some(options) = &self.replay_options {
            ensure!(
                options
                    .buffer_seconds
                    .is_none_or(|s| (1..=MAX_REPLAY_SECONDS).contains(&s)),
                "Replay buffer must be automatic or 1–{MAX_REPLAY_SECONDS} seconds"
            );
            ensure!(
                options.copy_key.len() <= 64 && !options.copy_key.contains('\0'),
                "Invalid clip and copy shortcut"
            );
            for action in &options.extra {
                ensure!(
                    action.key.len() <= 64
                        && !action.key.contains('\0')
                        && (1..=MAX_REPLAY_SECONDS).contains(&action.seconds),
                    "Choose a valid replay shortcut and a length of 1–{MAX_REPLAY_SECONDS} seconds"
                );
            }
        }
        ensure!(ENCODERS.contains(&self.encoder.as_str()), "Unknown encoder");
        ensure!(
            valid_target(&self.target),
            "Choose a display, game or window"
        );
        for s in [
            &self.desktop_audio,
            &self.microphone,
            &self.save_hotkey,
            &self.session_hotkey,
            &self.bookmark_hotkey,
            self.screenshot_hotkey.as_deref().unwrap_or_default(),
            self.preview_hotkey.as_deref().unwrap_or_default(),
        ] {
            ensure!(
                s.len() <= 1024 && !s.contains('\0'),
                "Invalid audio source or shortcut"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_displays_use_canonical_ids_and_native_encoders() {
        let mut settings = Settings {
            target: "display:mac:00112233445566778899aabbccddeeff".into(),
            ..Default::default()
        };
        assert_eq!(settings.validate().is_ok(), cfg!(target_os = "macos"));
        for id in ["", "abc", &"G".repeat(32), &"A".repeat(32), &"0".repeat(33)] {
            settings.target = format!("display:mac:{id}");
            assert!(settings.validate().is_err());
        }
        settings.target = "display:0".into();
        settings.encoder = "videotoolbox".into();
        assert_eq!(settings.validate().is_ok(), cfg!(target_os = "macos"));
    }

    #[test]
    fn only_enabled_actions_extend_the_shared_buffer() {
        let mut settings = Settings::default();
        assert_eq!(
            (settings.save_hotkey.as_str(), settings.replay_seconds),
            ("F8", 30)
        );
        assert_eq!(
            settings.alternate_replays(),
            [("", 120), ("", 300), ("", 600)]
        );
        assert_eq!(settings.replay_buffer_seconds(), 30);
        settings.replay_options = Some(ReplayOptions::default());
        settings.preferences = Some(Preferences {
            alternate_key: "Shift+F8".into(),
            alternate_seconds: 127,
            ..Default::default()
        });
        settings.save_hotkey.clear();
        settings.replay_options.as_mut().unwrap().buffer_seconds = Some(43);
        assert_eq!(settings.replay_buffer_seconds(), 127);
        settings.replay_options.as_mut().unwrap().extra[1].key = "Alt+F8".into();
        assert_eq!(settings.replay_buffer_seconds(), 600);
        settings.replay_options.as_mut().unwrap().extra[1]
            .key
            .clear();
        settings.preferences.as_mut().unwrap().alternate_key.clear();
        assert_eq!(settings.replay_buffer_seconds(), 43);
        settings.replay_seconds = 58;
        assert_eq!(settings.replay_buffer_seconds(), 58);
    }

    #[test]
    fn replay_durations_are_bounded_including_custom_and_unassigned_actions() {
        for seconds in [0, 1, 299, 301, 599, 600, 601, u32::MAX] {
            let valid = (1..=600).contains(&seconds);
            let mut s = Settings {
                replay_seconds: seconds,
                ..Default::default()
            };
            assert_eq!(s.validate().is_ok(), valid);
            s.replay_seconds = 30;
            s.preferences = Some(Preferences {
                alternate_key: "F9".into(),
                alternate_seconds: seconds,
                ..Default::default()
            });
            assert_eq!(s.validate().is_ok(), valid);
            s.preferences = None;
            s.replay_options.get_or_insert_default().buffer_seconds = Some(seconds);
            assert_eq!(s.validate().is_ok(), valid);
            s.replay_options.as_mut().unwrap().buffer_seconds = None;
            for index in 0..2 {
                s.replay_options.as_mut().unwrap().extra[index].seconds = seconds;
                assert_eq!(s.validate().is_ok(), valid);
                s.replay_options.as_mut().unwrap().extra[index].seconds = 60;
            }
        }
    }

    #[test]
    fn named_displays_are_bounded_linux_targets() {
        let mut settings = Settings {
            target: "display:x11:RFAteA".into(),
            ..Default::default()
        };
        assert_eq!(settings.validate().is_ok(), cfg!(target_os = "linux"));
        for id in ["", "a:b", "a/b", "a b", &"a".repeat(1025)] {
            settings.target = format!("display:x11:{id}");
            assert!(settings.validate().is_err());
        }
    }

    #[test]
    fn old_settings_omit_theme_and_saved_choices_round_trip() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.theme, None);
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("theme")
                .is_none()
        );
        for (theme, name) in [
            (AppTheme::Default, "default"),
            (AppTheme::OhneB, "ohneb"),
            (AppTheme::Oled, "oled"),
        ] {
            settings.theme = Some(theme);
            let saved = serde_json::to_value(&settings).unwrap();
            assert_eq!(saved["theme"], name);
            assert_eq!(serde_json::from_value::<Settings>(saved).unwrap(), settings);
        }
    }

    #[test]
    fn old_settings_keep_unity_gain_and_native_cursor_behavior() {
        let legacy: Settings = serde_json::from_str("{}").unwrap();
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("recording_options")
                .is_none()
        );
        let options = legacy.recording_options.unwrap_or_default();
        assert_eq!((options.system_volume, options.mic_volume), (100, 100));
        assert!(options.capture_cursor && !options.mono_mic);
        assert!(!options.recording_sounds);
        let audible = RecordingOptions {
            recording_sounds: true,
            ..options
        };
        assert!(options.same_capture(audible));
        assert!(!options.same_capture(RecordingOptions {
            mono_mic: true,
            ..audible
        }));

        let invalid: Settings =
            serde_json::from_str(r#"{"recording_options":{"mic_volume":101}}"#).unwrap();
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn saved_track_modes_round_trip_legacy_booleans() {
        assert_eq!(Preferences::default().audio_tracks, AudioTracks::Mixed);
        for (saved, mode) in [
            ("false", AudioTracks::Mixed),
            ("true", AudioTracks::Separate),
            (r#""per_application""#, AudioTracks::PerApplication),
        ] {
            let p: Preferences =
                serde_json::from_str(&format!(r#"{{"separate_tracks":{saved}}}"#)).unwrap();
            assert_eq!(p.audio_tracks, mode);
            assert_eq!(
                serde_json::to_value(p).unwrap()["separate_tracks"].to_string(),
                saved
            );
        }
    }

    #[test]
    fn additional_devices_are_optional_distinct_and_recorded_once() {
        let saved = serde_json::to_string(&Preferences::default()).unwrap();
        assert!(!saved.contains("devices"));
        let device = |name: &str, volume| DeviceAudio {
            name: name.into(),
            volume,
        };
        let mut settings = Settings {
            desktop_audio: "System".into(),
            preferences: Some(Preferences {
                devices: vec![device("Game", 100), device("System", 50), device("Chat", 0)],
                ..Default::default()
            }),
            ..Default::default()
        };
        settings.validate().unwrap();
        let round_trip: Settings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(round_trip, settings);
        let used = |s: &Settings| s.output_devices().map(|(i, _)| i).collect::<Vec<_>>();
        assert_eq!(
            used(&settings),
            if cfg!(windows) { vec![0, 2] } else { vec![] }
        );
        settings.desktop_audio = crate::APPLICATION_AUDIO.into();
        assert!(used(&settings).is_empty());
        settings.desktop_audio.clear();
        assert_eq!(used(&settings).len(), if cfg!(windows) { 3 } else { 0 });

        fn devices(s: &mut Settings) -> &mut Vec<DeviceAudio> {
            &mut s.preferences.as_mut().unwrap().devices
        }
        for invalid in [
            device("Game", 100),
            device("default", 100),
            device(crate::APPLICATION_AUDIO, 100),
            device(" ", 100),
            device("Music", 101),
        ] {
            devices(&mut settings).push(invalid);
            assert!(settings.validate().is_err());
            devices(&mut settings).pop();
        }
        devices(&mut settings)
            .extend((3..MAX_AUDIO_DEVICES).map(|i| device(&format!("Extra {i}"), 100)));
        settings.validate().unwrap();
        devices(&mut settings).push(device("Overflow", 100));
        assert!(settings.validate().is_err());
    }

    #[test]
    fn shortcut_defaults_preserve_saved_bindings() {
        let defaults: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.save_hotkey, "F8");
        assert_eq!(
            defaults.session_hotkey,
            if cfg!(target_os = "macos") {
                "Option+F7"
            } else {
                "Alt+F7"
            }
        );
        assert_eq!(defaults.bookmark_hotkey, "F8");
        assert!(defaults.screenshot_hotkey.is_none());
        assert!(defaults.preview_hotkey.is_none());
        let legacy = serde_json::to_value(&defaults).unwrap();
        assert!(legacy.get("screenshot_hotkey").is_none());
        assert!(legacy.get("preview_hotkey").is_none());

        let saved: Settings = serde_json::from_str(
            r#"{"save_hotkey":"Ctrl+Alt+F8","session_hotkey":"Win+S","bookmark_hotkey":""}"#,
        )
        .unwrap();
        assert_eq!(saved.save_hotkey, "Ctrl+Alt+F8");
        assert_eq!(saved.session_hotkey, "Win+S");
        assert!(saved.bookmark_hotkey.is_empty());
        let disabled: Settings =
            serde_json::from_str(r#"{"screenshot_hotkey":"","preview_hotkey":""}"#).unwrap();
        assert_eq!(disabled.screenshot_hotkey.as_deref(), Some(""));
        assert_eq!(disabled.preview_hotkey.as_deref(), Some(""));
    }

    #[test]
    fn settings_boundaries() {
        Settings::default().validate().unwrap();
        assert!(
            Settings {
                width: 127,
                ..Settings::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            Settings {
                replay_seconds: u32::MAX,
                ..Settings::default()
            }
            .validate()
            .is_err()
        );
    }
}
