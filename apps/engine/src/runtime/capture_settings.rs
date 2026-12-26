//! Compare effective settings after applying the selected game's preset.
use clipp_protocol::{Preferences, Settings};

pub(super) fn same_stream(current: &Settings, next: &Settings) -> bool {
    let defaults = Preferences::default();
    let audio = current.preferences.as_ref().unwrap_or(&defaults);
    let next_audio = next.preferences.as_ref().unwrap_or(&defaults);
    current.replay_enabled == next.replay_enabled
        && current.target == next.target
        && current.width == next.width
        && current.height == next.height
        && current.fps == next.fps
        && current.bitrate_kbps == next.bitrate_kbps
        && current.encoder == next.encoder
        && current.encoding.unwrap_or_default() == next.encoding.unwrap_or_default()
        && current.desktop_audio == next.desktop_audio
        && current.microphone == next.microphone
        && audio.applications == next_audio.applications
        && audio.game_volume == next_audio.game_volume
        && audio.talk_key == next_audio.talk_key
        && audio.separate_tracks == next_audio.separate_tracks
        && current
            .recording_options
            .unwrap_or_default()
            .same_capture(next.recording_options.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clipp_protocol::{Encoding, RecordingOptions, VideoFormat};

    #[test]
    fn playback_shortcuts_and_notifications_leave_the_stream_alone() {
        let next = Settings {
            playback_volume: Some(50),
            save_hotkey: "Ctrl+F8".into(),
            recording_options: Some(RecordingOptions {
                recording_sounds: !RecordingOptions::default().recording_sounds,
                ..Default::default()
            }),
            preferences: Some(Preferences {
                budget_gib: 20,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(same_stream(&Settings::default(), &next));
    }

    #[test]
    fn video_and_mixer_edits_require_a_new_stream() {
        let current = Settings::default();
        let changes: &[fn(&mut Settings)] = &[
            |s| s.target = "display:1".into(),
            |s| s.replay_enabled = true,
            |s| s.fps = 30,
            |s| s.width = 1280,
            |s| s.height = 720,
            |s| s.bitrate_kbps = 5000,
            |s| s.encoder = "software".into(),
            |s| {
                s.encoding = Some(Encoding {
                    format: VideoFormat::Hevc,
                    ..Default::default()
                })
            },
            |s| s.desktop_audio.clear(),
            |s| s.microphone = "default".into(),
            |s| s.recording_options.get_or_insert_default().capture_cursor = false,
            |s| s.preferences.get_or_insert_default().game_volume = Some(80),
            |s| s.preferences.get_or_insert_default().talk_key = 0xA3,
            |s| s.preferences.get_or_insert_default().separate_tracks = true,
        ];
        for change in changes {
            let mut next = current.clone();
            change(&mut next);
            assert!(!same_stream(&current, &next), "{next:?}");
        }
    }
}
