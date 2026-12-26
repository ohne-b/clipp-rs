use crate::Settings;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::path::Prefix;
use std::path::{Component, Path, PathBuf};

pub fn local_path(path: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    {
        return false;
    }
    path.is_absolute()
}

pub fn executable_path(path: &Path) -> bool {
    local_path(path)
        && !path.components().any(|c| c == Component::ParentDir)
        && (!cfg!(windows)
            || path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")))
}

#[cfg(windows)]
pub fn executable_key(path: &Path) -> String {
    normalized_path(path).to_string_lossy().to_lowercase()
}

#[cfg(not(windows))]
pub fn executable_key(path: &Path) -> String {
    normalized_path(path).to_string_lossy().into_owned()
}

#[cfg(not(windows))]
pub fn normalized_path(path: &Path) -> PathBuf {
    path.components().collect()
}

#[cfg(windows)]
pub fn normalized_path(path: &Path) -> PathBuf {
    let mut key = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::VerbatimDisk(letter) | Prefix::Disk(letter) => {
                    key.push(format!("{}:", letter as char))
                }
                _ => key.push(prefix.as_os_str()),
            },
            Component::ParentDir
                if matches!(key.components().next_back(), Some(Component::Normal(_))) =>
            {
                key.pop();
            }
            Component::ParentDir if !key.has_root() => key.push(".."),
            Component::ParentDir | Component::CurDir => {}
            Component::RootDir => key.push(r"\"),
            Component::Normal(part) => key.push(part),
        }
    }
    key
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameMode {
    #[default]
    Clips,
    Session,
    Off,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GamePreset {
    pub executable: PathBuf,
    pub name: String,
    pub mode: GameMode,
    pub resolution: Option<[u32; 2]>,
    pub fps: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub encoder: Option<String>,
    pub replay_seconds: Option<u32>,
    pub desktop_audio: Option<String>,
    pub microphone: Option<String>,
    pub system_volume: Option<u8>,
    pub mic_volume: Option<u8>,
    pub mono_mic: Option<bool>,
    pub capture_cursor: Option<bool>,
}

impl GamePreset {
    pub fn apply(&self, settings: &mut Settings) {
        if let Some([w, h]) = self.resolution {
            (settings.width, settings.height) = (w, h);
        }
        settings.fps = self.fps.unwrap_or(settings.fps);
        settings.bitrate_kbps = self.bitrate_kbps.unwrap_or(settings.bitrate_kbps);
        settings.replay_seconds = self.replay_seconds.unwrap_or(settings.replay_seconds);
        for (target, value) in [
            (&mut settings.encoder, &self.encoder),
            (&mut settings.desktop_audio, &self.desktop_audio),
            (&mut settings.microphone, &self.microphone),
        ] {
            if let Some(value) = value {
                target.clone_from(value);
            }
        }
        let mut options = settings.recording_options.unwrap_or_default();
        options.system_volume = self.system_volume.unwrap_or(options.system_volume);
        options.mic_volume = self.mic_volume.unwrap_or(options.mic_volume);
        options.capture_cursor = self.capture_cursor.unwrap_or(options.capture_cursor);
        options.mono_mic = self.mono_mic.unwrap_or(options.mono_mic);
        settings.recording_options = Some(options);
    }

    pub fn validate(&self) -> Result<()> {
        let path = &self.executable;
        ensure!(
            executable_path(path)
                && path
                    .to_str()
                    .is_some_and(|s| s.len() <= 1024 && !s.contains('\0')),
            "Choose a game executable on a local drive"
        );
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 256
                && !self.name.contains(char::is_control),
            "Choose a valid game name"
        );
        let mut effective = Settings::default();
        self.apply(&mut effective);
        effective.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_presets_keep_case_and_reject_relative_paths() {
        assert_ne!(
            executable_key(Path::new("/Games/A")),
            executable_key(Path::new("/games/a"))
        );
        assert!(!executable_path(Path::new("games/A")));
        assert!(!executable_path(Path::new("/games/../A")));
    }
    #[test]
    fn overrides_only_selected_fields() {
        let defaults = Settings {
            width: 1280,
            replay_seconds: 45,
            ..Default::default()
        };
        let mut effective = defaults.clone();
        let mut preset = GamePreset {
            executable: if cfg!(windows) {
                r"C:\Games\Arena.exe"
            } else {
                "/games/arena"
            }
            .into(),
            name: "Arena".into(),
            fps: Some(24),
            microphone: Some(String::new()),
            ..Default::default()
        };
        preset.validate().unwrap();
        preset.apply(&mut effective);
        assert_eq!(
            (effective.width, effective.fps, effective.replay_seconds),
            (1280, 24, 45)
        );
        assert_eq!(defaults.fps, 60);
        preset.fps = Some(0);
        assert!(preset.validate().is_err());
    }
}
