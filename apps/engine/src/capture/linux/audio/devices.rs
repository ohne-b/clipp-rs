//! PulseAudio and PipeWire expose playback monitors alongside recording inputs.
//! The monitor_source field on a source names the sink it monitors.
use anyhow::{Context, Result};
use clipp_protocol::{
    Choice,
    media::{read_limited, run_media},
};
use serde::Deserialize;
use std::{process::Command, time::Duration};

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
    serde_json::from_slice(&bytes).context("Read PulseAudio source roles")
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

    #[test]
    fn roles_come_from_the_server_even_when_names_are_misleading() {
        let sources = serde_json::from_str(
            r#"[
            {"name":"loopback","monitor_source":"headphones"},
            {"name":"studio.monitor","monitor_source":""}
        ]"#,
        )
        .unwrap();
        let (output, mics) = choices_for(sources);
        assert_eq!(output.len(), 3);
        assert_eq!(output[2].id, "loopback");
        assert_eq!(output[2].label, "headphones");
        assert_eq!(mics.len(), 3);
        assert_eq!(mics[2].id, "studio.monitor");
    }
}
