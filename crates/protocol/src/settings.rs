use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub target: String,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub bitrate_kbps: u32,
    pub replay_seconds: u32,
    pub encoder: String,
    pub desktop_audio: String,
    pub microphone: String,
    pub replay_enabled: bool,
    pub save_hotkey: String,
    pub session_hotkey: String,
    pub bookmark_hotkey: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            target: "display:0".into(),
            fps: 60,
            width: 1920,
            height: 1080,
            bitrate_kbps: 12000,
            replay_seconds: 30,
            encoder: "auto".into(),
            desktop_audio: "default".into(),
            microphone: String::new(),
            replay_enabled: false,
            save_hotkey: "Ctrl+Alt+F8".into(),
            session_hotkey: "Ctrl+Alt+F9".into(),
            bookmark_hotkey: "Ctrl+Alt+F7".into(),
        }
    }
}
impl Settings {
    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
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
            ),
            "Unknown encoder"
        );
        let valid_target = self.target.split_once(':').is_some_and(|(kind, id)| {
            matches!(kind, "window" | "display") && id.parse::<u64>().is_ok()
        });
        ensure!(valid_target, "Choose a display or window");
        for s in [
            &self.desktop_audio,
            &self.microphone,
            &self.save_hotkey,
            &self.session_hotkey,
            &self.bookmark_hotkey,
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
