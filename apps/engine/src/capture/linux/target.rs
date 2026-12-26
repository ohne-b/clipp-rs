use super::x11::{self, Monitor, Ticket, desktop};
use crate::capture::games;
use anyhow::{Context, Result, ensure};
use clipp_protocol::{AUTO_GAME, Choice, Settings};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use crate::linux::wayland;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Selector {
    Display(Monitor),
    Window(Ticket),
    PortalMonitor,
    PortalWindow,
}

impl Selector {
    pub(crate) fn restore_display(settings: &mut Settings) -> Option<&'static str> {
        let id = settings.target.strip_prefix("display:")?;
        if wayland() {
            return None;
        }
        if id.starts_with("x11:") {
            return (settings.replay_enabled && x11::monitor(&settings.target).is_err())
                .then_some("The saved display is unavailable. Select a display to resume Replay");
        }
        // Index-only preview settings cannot prove which output was selected.
        // Resolve the initial default for the picker, but never resume by index.
        if id == "0"
            && let Ok(id) = x11::default_display()
        {
            settings.target = id;
        }
        settings
            .replay_enabled
            .then_some("Check the selected display before turning Replay on")
    }

    pub(in crate::capture) fn resolve(target: &str, selected: Option<&Binding>) -> Result<Self> {
        if wayland() {
            return match target {
                "display:0" => Ok(Self::PortalMonitor),
                "portal:window" => Ok(Self::PortalWindow),
                _ => anyhow::bail!("Choose a display or window through the desktop sharing dialog"),
            };
        }
        if target.starts_with("display:") {
            return Ok(Self::Display(x11::monitor(target)?));
        }
        let binding = selected.context("Waiting for a recognized game or selected window")?;
        ensure!(
            target == AUTO_GAME || target == format!("window:{}", binding.ticket.id),
            "Select the window again"
        );
        desktop()?.check(binding.ticket)?;
        Ok(Self::Window(binding.ticket))
    }

    pub(crate) fn check(self) -> Result<()> {
        match self {
            Self::Window(ticket) => desktop()?.check(ticket)?,
            Self::Display(monitor) => ensure!(
                desktop()?.monitors()?.contains(&monitor),
                "Display layout changed. Select the display again"
            ),
            Self::PortalMonitor | Self::PortalWindow => {}
        }
        Ok(())
    }

    pub(crate) fn executable(self) -> Option<PathBuf> {
        match self {
            Self::Window(ticket) => {
                let x = desktop().ok()?;
                x.check(ticket).ok()?;
                x.executable(ticket.xid)
            }
            Self::Display(monitor) => {
                let x = desktop().ok()?;
                x.executable(x.foreground(monitor)?)
            }
            _ => None,
        }
    }
}

pub(crate) struct Binding {
    ticket: Ticket,
    pub(crate) executable: Option<PathBuf>,
}

impl Binding {
    pub fn alive(&self) -> bool {
        Selector::Window(self.ticket).check().is_ok()
    }

    pub fn prepare(
        target: &mut String,
        previous: Option<&Arc<Self>>,
        offers: &WindowOffers,
    ) -> Result<Option<Arc<Self>>> {
        if !wayland() && target == "display:0" {
            *target = x11::default_display()?;
        }
        let Some(id) = target.strip_prefix("window:") else {
            return Ok(None);
        };
        let id = id.parse::<u64>()?;
        if id == 0 {
            return Ok(None);
        }
        if let Some(prior) = previous.filter(|w| w.ticket.id == id) {
            return Ok(Some(Arc::clone(prior)));
        }
        let ticket = offers
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|t| t.id == id)
            .copied()
            .context("Refresh the window list")?;
        let x = desktop()?;
        x.check(ticket)?;
        Ok(Some(Arc::new(Self {
            ticket,
            executable: x.executable(ticket.xid),
        })))
    }
}

#[derive(Default)]
pub(crate) struct WindowOffers(Mutex<Vec<Ticket>>);

fn title(root: &Path, settings: &Settings, exe: &Path) -> Option<String> {
    settings
        .preset_for(Some(exe))
        .map(|p| p.name.clone())
        .or_else(|| games::recognize(root, exe))
}

pub(super) fn targets(
    offers: &WindowOffers,
    root: &Path,
    settings: &Settings,
) -> Result<Vec<Choice>> {
    if wayland() {
        return Ok(vec![
            Choice {
                id: "display:0".into(),
                label: "Choose a display when capture starts".into(),
            },
            Choice {
                id: "portal:window".into(),
                label: "Choose a window when capture starts".into(),
            },
        ]);
    }
    let mut x = desktop()?;
    let mut targets: Vec<_> = x
        .monitors()?
        .into_iter()
        .enumerate()
        .map(|(i, m)| {
            Ok(Choice {
                id: x.display_id(m)?,
                label: format!("Display {} · {} × {}", i + 1, m.width, m.height),
            })
        })
        .collect::<Result<_>>()?;
    let windows = x.windows()?;
    let mut offered = Vec::new();
    targets.push(Choice {
        id: AUTO_GAME.into(),
        label: "Automatically detect a game".into(),
    });
    for (ticket, name) in windows {
        let game = x
            .executable(ticket.xid)
            .and_then(|path| title(root, settings, &path));
        offered.push(ticket);
        targets.push(Choice {
            id: format!("window:{}", ticket.id),
            label: game.map_or(name, |s| format!("Game · {s}")),
        });
    }
    *offers.0.lock().unwrap() = offered;
    Ok(targets)
}

#[derive(Default)]
pub(crate) struct GameFinder {
    inspected: HashSet<Ticket>,
    next: Option<Instant>,
}

impl GameFinder {
    pub fn find(
        &mut self,
        _offers: &WindowOffers,
        root: &Path,
        settings: &Settings,
    ) -> Result<Option<Arc<Binding>>> {
        ensure!(!wayland(), "Select a window in the Wayland sharing dialog");
        let now = Instant::now();
        if self.next.is_some_and(|t| now < t) {
            return Ok(None);
        }
        self.next = Some(now + Duration::from_secs(2));
        let mut x = desktop()?;
        let windows = x.windows()?;
        self.inspected.retain(|ticket| x.check(*ticket).is_ok());
        for (ticket, _) in windows {
            if self.inspected.contains(&ticket) {
                continue;
            }
            let Some(exe) = x.executable(ticket.xid) else {
                continue;
            };
            self.inspected.insert(ticket);
            if games::automatic_candidate(root, settings, &exe) {
                return Ok(Some(Arc::new(Binding {
                    ticket,
                    executable: Some(exe),
                })));
            }
        }
        Ok(None)
    }
}
