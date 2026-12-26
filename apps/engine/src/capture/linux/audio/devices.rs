//! PulseAudio and PipeWire expose playback monitors alongside recording inputs.
//! The monitor_source field on a source names the sink it monitors.
use anyhow::{Context, Result};
use clipp_protocol::{
    Choice,
    media::{read_limited, run_media},
};
use serde::Deserialize;
use std::{process::Command, time::Duration};

#[derive(Default, Deserialize)]
struct Defaults {
    default_sink_name: Option<String>,
    default_source_name: Option<String>,
}

#[derive(Default)]
pub(in crate::capture::linux) struct Inputs {
    pub(super) output: Option<String>,
    pub(super) microphone: Option<String>,
}

#[derive(Deserialize)]
struct Source {
    name: String,
    monitor_source: String,
}

impl Source {
    fn is_monitor(&self) -> bool {
        !self.monitor_source.is_empty()
    }
}

fn sources() -> Result<Vec<Source>> {
    // Device metadata can exceed the normal media command limit with several
    // HDMI profiles. Do not classify a partial response.
    let bytes = run_media(
        Command::new("pactl").args(["--format=json", "list", "sources"]),
        "List audio sources",
        Duration::from_secs(2),
        || false,
        |stdout| read_limited(stdout, 1024 * 1024),
    )
    .map_err(anyhow::Error::msg)?;
    let mut list: Vec<Source> =
        serde_json::from_slice(&bytes).context("Read PulseAudio source roles")?;
    // FFmpeg and PulseAudio interpret these as aliases instead of device IDs.
    list.retain(|s| !s.name.is_empty() && s.name != "default" && !s.name.starts_with('@'));
    Ok(list)
}

impl Inputs {
    pub(super) fn open(output: &str, mic: &str) -> Result<Self> {
        if output.is_empty() && mic.is_empty() {
            return Ok(Self::default());
        }
        let defaults = if output == "default" || mic == "default" {
            let bytes = crate::media_process::invoke(
                Command::new("pactl").args(["--format=json", "info"]),
                "Read default audio devices",
                Duration::from_secs(2),
            )
            .map_err(anyhow::Error::msg)?;
            serde_json::from_slice(&bytes).context("Read PulseAudio defaults")?
        } else {
            Defaults::default()
        };
        Self::resolve(&sources()?, &defaults, output, mic)
    }

    fn resolve(sources: &[Source], defaults: &Defaults, output: &str, mic: &str) -> Result<Self> {
        let mut inputs = Self::default();
        if !output.is_empty() {
            let source = sources
                .iter()
                .filter(|s| s.is_monitor())
                .find(|s| match output {
                    "default" => defaults.default_sink_name.as_ref() == Some(&s.monitor_source),
                    id => s.name == id,
                })
                .context("Output monitor unavailable. Choose an output or turn off system audio")?;
            inputs.output = Some(source.name.clone());
        }
        if !mic.is_empty() {
            let id = match mic {
                "default" => defaults.default_source_name.as_deref(),
                id => Some(id),
            };
            let source = sources
                .iter()
                .find(|s| !s.is_monitor() && Some(s.name.as_str()) == id)
                .context("Microphone unavailable. Choose a microphone or turn it off")?;
            inputs.microphone = Some(source.name.clone());
        }
        Ok(inputs)
    }
}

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

fn choices_for(sources: Vec<Source>) -> (Vec<Choice>, Vec<Choice>) {
    let (mut output, mut mics) = (devices(true), devices(false));
    for source in sources {
        if source.is_monitor() {
            output.push(Choice {
                id: source.name,
                label: source.monitor_source,
            });
        } else {
            mics.push(Choice {
                label: source.name.clone(),
                id: source.name,
            });
        }
    }
    (output, mics)
}

pub(in crate::capture::linux) fn choices() -> (Vec<Choice>, Vec<Choice>) {
    choices_for(sources().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<Source> {
        serde_json::from_str(
            r#"[
            {"name":"loopback","monitor_source":"headphones"},
            {"name":"studio.monitor","monitor_source":""}
        ]"#,
        )
        .unwrap()
    }

    #[test]
    fn roles_come_from_the_server_even_when_names_are_misleading() {
        let (output, mics) = choices_for(fixture());
        assert_eq!(output.len(), 3);
        assert_eq!(output[2].id, "loopback");
        assert_eq!(output[2].label, "headphones");
        assert_eq!(mics.len(), 3);
        assert_eq!(mics[2].id, "studio.monitor");
    }

    #[test]
    fn resolve_defaults_to_concrete_sources_once() -> Result<()> {
        let defaults = Defaults {
            default_sink_name: Some("headphones".into()),
            default_source_name: Some("studio.monitor".into()),
        };
        let inputs = Inputs::resolve(&fixture(), &defaults, "default", "default")?;
        assert_eq!(inputs.output.as_deref(), Some("loopback"));
        assert_eq!(inputs.microphone.as_deref(), Some("studio.monitor"));
        Ok(())
    }

    #[test]
    fn reject_missing_and_wrong_role_inputs_even_when_the_default_is_a_monitor() {
        let defaults = Defaults {
            default_source_name: Some("loopback".into()),
            ..Default::default()
        };
        for (output, mic) in [
            ("", "default"),
            ("", "loopback"),
            ("studio.monitor", ""),
            ("missing", ""),
            ("default", ""),
            ("", "missing"),
        ] {
            assert!(Inputs::resolve(&fixture(), &defaults, output, mic).is_err());
        }
        assert!(Inputs::resolve(&fixture(), &defaults, "loopback", "studio.monitor").is_ok());
        assert!(Inputs::open("", "").is_ok());
    }
}
