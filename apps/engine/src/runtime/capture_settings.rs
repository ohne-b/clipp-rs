//! Compare effective settings after applying the selected game's preset.
use clipp_protocol::{Preferences, Settings};

/// A switch that must stop replay before trying to open the next source.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct SourceSwitch {
    pub retire_target: bool,
    pub retain_audio: bool,
}

pub(super) fn source_switch(
    current: &Settings,
    next: &Settings,
    exe: Option<&std::path::Path>,
    retain_input_selection: bool,
) -> Option<SourceSwitch> {
    let target_changed = current.target != next.target;
    let device_changed =
        current.desktop_audio != next.desktop_audio || current.microphone != next.microphone;
    let retire_target = retain_input_selection && target_changed;
    let retain_audio = retain_input_selection && audio_changed(current, next, exe);
    (retire_target
        || retain_audio
        || (current.replay_enabled && (target_changed || device_changed)))
        .then_some(SourceSwitch {
            retire_target,
            retain_audio,
        })
}

impl SourceSwitch {
    // Keep unrelated settings transactional. A rejected switch must never
    // leave the previous display or ungated microphone armed for a shortcut.
    pub fn retain_selection(&self, current: &mut Settings, next: &Settings) {
        if self.retain_audio {
            keep_audio_selection(current, next);
        }
        if self.retire_target {
            current.target = if next.target.starts_with("window:") {
                "window:0".into()
            } else {
                next.target.clone()
            };
        }
    }
}

fn audio_changed(current: &Settings, next: &Settings, exe: Option<&std::path::Path>) -> bool {
    let defaults = Preferences::default();
    let a = current.preferences.as_ref().unwrap_or(&defaults);
    let b = next.preferences.as_ref().unwrap_or(&defaults);
    let levels = |s: &Settings| {
        let options = s.recording_options.unwrap_or_default();
        (options.system_volume, options.mic_volume)
    };
    let preset = |s: &Settings| {
        s.preset_for(exe)
            .map(|p| {
                (
                    p.desktop_audio.clone(),
                    p.microphone.clone(),
                    p.system_volume,
                    p.mic_volume,
                )
            })
            .unwrap_or_default()
    };
    current.desktop_audio != next.desktop_audio
        || current.microphone != next.microphone
        || a.talk_key != b.talk_key
        || a.applications != b.applications
        || a.devices != b.devices
        || a.game_volume != b.game_volume
        || levels(current) != levels(next)
        || (current.game_presets != next.game_presets && preset(current) != preset(next))
}

fn keep_audio_selection(current: &mut Settings, next: &Settings) {
    current.desktop_audio.clone_from(&next.desktop_audio);
    current.microphone.clone_from(&next.microphone);
    current.game_presets.clone_from(&next.game_presets);
    let mut prefs = current.preferences.take().unwrap_or_default();
    let audio = next.preferences.as_ref().cloned().unwrap_or_default();
    prefs.applications = audio.applications;
    prefs.devices = audio.devices;
    prefs.game_volume = audio.game_volume;
    prefs.talk_key = audio.talk_key;
    current.preferences = (prefs != Preferences::default()).then_some(prefs);
    let mut options = current.recording_options.unwrap_or_default();
    let levels = next.recording_options.unwrap_or_default();
    options.mic_volume = levels.mic_volume;
    options.system_volume = levels.system_volume;
    current.recording_options = (options != Default::default()).then_some(options);
}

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
        && audio.devices == next_audio.devices
        && audio.game_volume == next_audio.game_volume
        && audio.talk_key == next_audio.talk_key
        && audio.audio_tracks == next_audio.audio_tracks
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
    fn a_rejected_window_offer_leaves_no_display_or_old_audio_to_reopen() {
        let mut current = Settings {
            target: "display:1".into(),
            microphone: "prior".into(),
            replay_enabled: false,
            ..Default::default()
        };
        let next = Settings {
            target: "window:123".into(),
            microphone: "next".into(),
            fps: 30,
            ..current.clone()
        };
        let change = source_switch(&current, &next, None, true).unwrap();
        change.retain_selection(&mut current, &next);
        assert_eq!(current.target, "window:0");
        assert_eq!(current.microphone, "next");
        assert_ne!(current.fps, next.fps);
    }

    #[test]
    fn transactional_switch_stops_only_armed_replay_and_keeps_saved_choices() {
        let mut current = Settings {
            replay_enabled: false,
            ..Default::default()
        };
        let next = Settings {
            target: "window:123".into(),
            ..current.clone()
        };
        assert!(source_switch(&current, &next, None, false).is_none());
        current.replay_enabled = true;
        let mut saved = current.clone();
        let change = source_switch(&current, &next, None, false).unwrap();
        change.retain_selection(&mut saved, &next);
        assert_eq!(saved, current);
        assert!(source_switch(&current, &current, None, true).is_none());
    }

    #[test]
    fn playback_shortcuts_and_notifications_leave_the_stream_alone() {
        let next = Settings {
            playback_volume: Some(50),
            replay_seconds: 53,
            replay_options: Some(clipp_protocol::ReplayOptions {
                buffer_seconds: Some(600),
                ..Default::default()
            }),
            save_hotkey: "Ctrl+F8".into(),
            preview_hotkey: Some("Ctrl+Alt+P".into()),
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
    fn a_failed_audio_switch_cannot_restore_an_old_mix_or_ungated_microphone() {
        let mut current = Settings {
            microphone: "default".into(),
            preferences: Some(Preferences {
                budget_gib: 8,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut next = Settings {
            desktop_audio: clipp_protocol::APPLICATION_AUDIO.into(),
            microphone: "missing-device".into(),
            preferences: Some(Preferences {
                game_volume: Some(80),
                talk_key: 0xA3,
                ..Default::default()
            }),
            fps: 30,
            ..Default::default()
        };
        assert!(audio_changed(&current, &next, None));
        keep_audio_selection(&mut current, &next);
        assert!(!audio_changed(&current, &next, None));
        assert_eq!(current.fps, 60);
        assert_eq!(current.preferences.as_ref().unwrap().budget_gib, 8);
        next.preferences.as_mut().unwrap().game_volume = None;
        assert!(audio_changed(&current, &next, None));
        keep_audio_selection(&mut current, &next);
        next.preferences.as_mut().unwrap().talk_key = 0xA5;
        assert!(audio_changed(&current, &next, None));
        keep_audio_selection(&mut current, &next);
        let devices = &mut next.preferences.as_mut().unwrap().devices;
        devices.push(clipp_protocol::DeviceAudio {
            name: "Chat".into(),
            volume: 100,
        });
        assert!(audio_changed(&current, &next, None));
        keep_audio_selection(&mut current, &next);
        assert!(!audio_changed(&current, &next, None));
        let exe = std::path::Path::new("/Games/Pilot");
        next.game_presets.push(clipp_protocol::GamePreset {
            executable: exe.into(),
            microphone: Some(String::new()),
            ..Default::default()
        });
        assert!(!audio_changed(&current, &next, None));
        assert!(audio_changed(&current, &next, Some(exe)));
        keep_audio_selection(&mut current, &next);
        assert!(!audio_changed(&current, &next, Some(exe)));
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
            |s| {
                let devices = &mut s.preferences.get_or_insert_default().devices;
                devices.push(clipp_protocol::DeviceAudio {
                    name: "Chat".into(),
                    volume: 100,
                })
            },
            |s| {
                s.preferences.get_or_insert_default().audio_tracks =
                    clipp_protocol::AudioTracks::Separate
            },
        ];
        for change in changes {
            let mut next = current.clone();
            change(&mut next);
            assert!(!same_stream(&current, &next), "{next:?}");
        }
    }
}
