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
pub const DEFAULT_SCREENSHOT_HOTKEY: &str = "F7";

fn valid_target(target: &str) -> bool {
    if target == AUTO_GAME || (cfg!(target_os = "linux") && target == "portal:window") {
        return true;
    }
    if let Some(name) = target.strip_prefix("display:x11:") {
        return cfg!(target_os = "linux")
            && (1..=1024).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    }
    target
        .split_once(':')
        .is_some_and(|(kind, id)| matches!(kind, "window" | "display") && id.parse::<u64>().is_ok())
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preferences {
    pub library_folder: Option<std::path::PathBuf>,
    pub budget_gib: u32,
    pub alternate_key: String,
    pub alternate_seconds: u32,
    pub applications: Vec<ApplicationAudio>,
    pub game_volume: Option<u8>,
    pub talk_key: u16,
    pub separate_tracks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplicationAudio {
    pub executable: std::path::PathBuf,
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
            encoder: "auto".into(),
            desktop_audio: "default".into(),
            microphone: String::new(),
            recording_options: None,
            encoding: None,
            replay_enabled: false,
            save_hotkey: "F8".into(),
            session_hotkey: "Alt+F7".into(),
            bookmark_hotkey: "F8".into(),
            screenshot_hotkey: None,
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
    pub fn replay_buffer_seconds(&self) -> u32 {
        let alternate = self
            .preferences
            .as_ref()
            .filter(|p| !p.alternate_key.is_empty())
            .map_or(0, |p| p.alternate_seconds);
        self.replay_seconds.max(alternate)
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
                    && p.applications.len() <= 8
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
                p.alternate_key.len() <= 64
                    && p.alternate_seconds <= 300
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
            (1..=300).contains(&self.replay_seconds),
            "Replay length must be 1–300 seconds"
        );
        ensure!(
            matches!(
                self.encoder.as_str(),
                "auto" | "nvenc" | "software" | "qsv" | "amf"
            ) || (cfg!(target_os = "linux") && self.encoder == "vaapi"),
            "Unknown encoder"
        );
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
    fn shortcut_defaults_preserve_saved_bindings() {
        let defaults: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(defaults.save_hotkey, "F8");
        assert_eq!(defaults.session_hotkey, "Alt+F7");
        assert_eq!(defaults.bookmark_hotkey, "F8");
        assert!(defaults.screenshot_hotkey.is_none());
        assert!(
            !serde_json::to_value(&defaults)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("screenshot_hotkey")
        );

        let saved: Settings = serde_json::from_str(
            r#"{"save_hotkey":"Ctrl+Alt+F8","session_hotkey":"Win+S","bookmark_hotkey":""}"#,
        )
        .unwrap();
        assert_eq!(saved.save_hotkey, "Ctrl+Alt+F8");
        assert_eq!(saved.session_hotkey, "Win+S");
        assert!(saved.bookmark_hotkey.is_empty());
        let disabled: Settings = serde_json::from_str(r#"{"screenshot_hotkey":""}"#).unwrap();
        assert_eq!(disabled.screenshot_hotkey.as_deref(), Some(""));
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
