//! PulseAudio and PipeWire expose playback monitors alongside recording inputs.
use super::client::Client;
use anyhow::{Context, Result, ensure};
use clipp_protocol::Choice;
use libpulse_binding::callbacks::ListResult;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Default)]
struct Defaults {
    default_sink_name: Option<String>,
    default_source_name: Option<String>,
}

#[derive(Default)]
pub(in crate::capture::linux) struct Inputs {
    pub(super) output: Option<Source>,
    pub(super) microphone: Option<Source>,
}

#[derive(Clone)]
pub(super) struct Source {
    pub name: String,
    pub index: u32,
    monitor_of: Option<String>,
}

fn sources(client: &mut Client) -> Result<Vec<Source>> {
    let list = Rc::new(RefCell::new(Vec::new()));
    let complete = Rc::new(Cell::new(false));
    let items = list.clone();
    let done = complete.clone();
    let operation = client
        .context
        .introspect()
        .get_source_info_list(move |item| {
            match item {
                ListResult::Item(info) => {
                    let Some(name) = &info.name else { return };
                    if name.is_empty() || name == "default" || name.starts_with('@') {
                        return;
                    }
                    // A monitor with incomplete metadata must never become a microphone.
                    if info.monitor_of_sink.is_some() != info.monitor_of_sink_name.is_some() {
                        return;
                    }
                    items.borrow_mut().push(Source {
                        name: name.to_string(),
                        index: info.index,
                        monitor_of: info.monitor_of_sink_name.as_deref().map(str::to_owned),
                    });
                }
                ListResult::End => done.set(true),
                ListResult::Error => {}
            }
        });
    client.wait(operation)?;
    ensure!(complete.get(), "Could not list PulseAudio sources");
    Ok(list.take())
}

fn defaults(client: &mut Client) -> Result<Defaults> {
    let result = Rc::new(RefCell::new(None));
    let received = result.clone();
    let operation = client.context.introspect().get_server_info(move |info| {
        received.replace(Some(Defaults {
            default_sink_name: info.default_sink_name.as_deref().map(str::to_owned),
            default_source_name: info.default_source_name.as_deref().map(str::to_owned),
        }));
    });
    client.wait(operation)?;
    result
        .take()
        .context("Could not read default audio devices")
}

impl Inputs {
    pub(super) fn open(output: &str, mic: &str) -> Result<Self> {
        if output.is_empty() && mic.is_empty() {
            return Ok(Self::default());
        }
        let mut client = Client::connect()?;
        let defaults = if output == "default" || mic == "default" {
            defaults(&mut client)?
        } else {
            Defaults::default()
        };
        Self::resolve(&sources(&mut client)?, &defaults, output, mic)
    }

    fn resolve(sources: &[Source], defaults: &Defaults, output: &str, mic: &str) -> Result<Self> {
        let mut inputs = Self::default();
        if !output.is_empty() {
            let source = sources
                .iter()
                .filter(|s| s.monitor_of.is_some())
                .find(|s| match output {
                    "default" => defaults.default_sink_name == s.monitor_of,
                    id => s.name == id,
                })
                .context("Output monitor unavailable. Choose an output or turn off system audio")?;
            inputs.output = Some(source.clone());
        }
        if !mic.is_empty() {
            let id = match mic {
                "default" => defaults.default_source_name.as_deref(),
                id => Some(id),
            };
            let source = sources
                .iter()
                .find(|s| s.monitor_of.is_none() && Some(s.name.as_str()) == id)
                .context("Microphone unavailable. Choose a microphone or turn it off")?;
            inputs.microphone = Some(source.clone());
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
        if let Some(label) = source.monitor_of {
            output.push(Choice {
                id: source.name,
                label,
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
    choices_for(
        Client::connect()
            .and_then(|mut client| sources(&mut client))
            .unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<Source> {
        vec![
            Source {
                name: "loopback".into(),
                index: 50,
                monitor_of: Some("headphones".into()),
            },
            Source {
                name: "studio.monitor".into(),
                index: 61,
                monitor_of: None,
            },
        ]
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
        assert_eq!(inputs.output.unwrap().index, 50);
        assert_eq!(inputs.microphone.unwrap().index, 61);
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
