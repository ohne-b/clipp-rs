//! PipeWire's PulseAudio compatibility service exposes both recording
//! devices and output monitors to FFmpeg without changing desktop routing.
use anyhow::{Result, ensure};
use clipp_protocol::Settings;
use std::process::Command;

mod devices;
pub(super) use devices::{Inputs, choices};

pub(super) fn prepare(settings: &Settings) -> Result<Inputs> {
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
    Inputs::open(&settings.desktop_audio, &settings.microphone)
}

pub(super) fn configure(cmd: &mut Command, settings: &Settings, devices: &Inputs) {
    let output = devices.output.as_deref();
    let mic = devices.microphone.as_deref();
    if output.is_none() && mic.is_none() {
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
        let Some(source) = device else {
            if separate {
                chains.push(format!("anullsrc=r=48000:cl=stereo[{name}]"))
            }
            continue;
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
        assert!(prepare(&settings).is_err());
    }
}
