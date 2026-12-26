//! PipeWire's PulseAudio compatibility service exposes both recording
//! devices and output monitors to FFmpeg without changing desktop routing.
use anyhow::{Result, ensure};
use clipp_protocol::{Choice, Settings};
use std::process::Command;

fn devices(output: bool) -> Vec<Choice> {
    vec![
        Choice {
            id: String::new(),
            label: "Off".into(),
        },
        Choice {
            id: "default".into(),
            label: if output {
                "Default output"
            } else {
                "Default microphone"
            }
            .into(),
        },
    ]
}

pub(super) fn choices() -> (Vec<Choice>, Vec<Choice>) {
    let (mut output, mut mics) = (devices(true), devices(false));
    let bytes = crate::media_process::invoke(
        Command::new("pactl").args(["list", "short", "sources"]),
        "List audio sources",
        std::time::Duration::from_secs(2),
    );
    if let Ok(bytes) = bytes {
        for line in String::from_utf8_lossy(&bytes).lines() {
            if let Some(name) = line.split_whitespace().nth(1) {
                let (list, label) = match name.strip_suffix(".monitor") {
                    Some(sink) => (&mut output, sink),
                    None => (&mut mics, name),
                };
                list.push(Choice {
                    id: name.into(),
                    label: label.into(),
                });
            }
        }
    }
    (output, mics)
}

pub(super) fn validate(settings: &Settings) -> Result<()> {
    ensure!(
        settings.desktop_audio != clipp_protocol::APPLICATION_AUDIO,
        "Application-only audio is unavailable. Select an output or turn off system audio"
    );
    ensure!(
        settings
            .preferences
            .as_ref()
            .is_none_or(|p| p.talk_key == 0),
        "Push to talk requires a supported input binding"
    );
    Ok(())
}

pub(super) fn configure(cmd: &mut Command, settings: &Settings) {
    let output = &settings.desktop_audio;
    let mic = &settings.microphone;
    if output.is_empty() && mic.is_empty() {
        cmd.args(["-map", "0:v:0", "-an"]);
        return;
    }
    let encoding = settings.encoding.unwrap_or_default();
    let options = settings.recording_options.unwrap_or_default();
    let separate = settings
        .preferences
        .as_ref()
        .is_some_and(|p| p.separate_tracks);
    let mut chains = Vec::new();
    let mut mix = String::new();
    let mut inputs = 0;
    for (name, device, gain) in [
        ("system", output, options.system_volume),
        ("mic", mic, options.mic_volume),
    ] {
        if device.is_empty() {
            if separate {
                chains.push(format!("anullsrc=r=48000:cl=stereo[{name}]"))
            }
            continue;
        }
        let source = match (name, device.as_str()) {
            ("system", "default") => "@DEFAULT_MONITOR@",
            ("mic", "default") => "@DEFAULT_SOURCE@",
            (_, id) => id,
        };
        cmd.args([
            "-thread_queue_size",
            "64",
            "-probesize",
            "32",
            "-f",
            "pulse",
            "-sample_rate",
            "48000",
            "-i",
            source,
        ]);
        inputs += 1;
        let mut chain = format!("[{inputs}:a]aresample=48000:async=1000:first_pts=0");
        if name == "mic" {
            if options.mono_mic {
                chain.push_str(",pan=mono|c0=0.5*c0+0.5*c1")
            }
            if encoding.suppress_mic_noise {
                chain.push_str(",afftdn=nf=-25")
            }
        }
        chain.push_str(&format!(
            ",aformat=channel_layouts=stereo,volume={gain}/100"
        ));
        if separate {
            chain.push_str(&format!(",asplit=2[{name}]"))
        }
        chain.push_str(&format!("[{name}mix]"));
        chains.push(chain);
        mix.push_str(&format!("[{name}mix]"));
    }
    chains.push(format!("{mix}amix=inputs={inputs}:normalize=0[mix]"));
    cmd.args([
        "-filter_complex",
        &chains.join(";"),
        "-map",
        "0:v:0",
        "-map",
        "[mix]",
    ]);
    if separate {
        cmd.args(["-map", "[system]", "-map", "[mic]"]);
    }
    cmd.args([
        "-c:a",
        "aac",
        "-b:a",
        &format!("{}k", encoding.audio.kbps()),
        "-ar",
        "48000",
        "-ac",
        "2",
        "-shortest",
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn application_audio_never_falls_back_to_the_default_monitor() {
        let settings = Settings {
            desktop_audio: clipp_protocol::APPLICATION_AUDIO.into(),
            ..Default::default()
        };
        assert!(validate(&settings).is_err());
    }
}
