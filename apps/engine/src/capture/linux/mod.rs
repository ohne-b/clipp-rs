mod audio;
mod encoding;
mod frame;
mod input;
mod pipewire;
mod pixels;
mod portal;
mod process;
pub(crate) mod screenshot;
mod target;
mod x11;

use anyhow::{Result, ensure};
use clipp_protocol::{Settings, Sources};
use std::{path::Path, sync::Arc};

pub(super) use encoding::candidates;
pub(super) use process::Encoder;
pub(crate) use target::{Binding, GameFinder, Selector, WindowOffers};

pub(crate) fn replay_policy() -> super::ReplayPolicy {
    super::ReplayPolicy {
        pause_on_source_loss: true,
        requires_grant: crate::linux::wayland(),
    }
}

pub(super) fn sources(
    offers: &WindowOffers,
    _selected: Option<&Binding>,
    root: &Path,
    settings: &Settings,
) -> Result<Sources> {
    let targets = target::targets(offers, root, settings)?;
    let (desktop_audio, microphones) = audio::choices();
    Ok(Sources {
        targets,
        desktop_audio,
        microphones,
        audio_applications: Vec::new(),
    })
}

// Keep source selection fixed across hardware and software encoder attempts.
pub(super) struct Prepared {
    video: Arc<input::Input>,
    audio: audio::Inputs,
}

pub(super) fn prepare(_tools: &Path, selector: Selector, settings: &Settings) -> Result<Prepared> {
    ensure!(
        !settings.encoding.unwrap_or_default().format.hdr(),
        "Choose an SDR format for Linux capture"
    );
    let audio = audio::prepare(settings)?;
    let cursor = settings
        .recording_options
        .unwrap_or_default()
        .capture_cursor;
    let video = Arc::new(input::Input::open(selector, cursor)?);
    Ok(Prepared { video, audio })
}

pub(super) fn backend(selector: Selector) -> &'static str {
    match selector {
        Selector::Display(_) => "x11",
        Selector::Window(_) => "xcomposite",
        Selector::PortalMonitor | Selector::PortalWindow => "pipewire",
    }
}

pub(super) fn source_failure(message: &str) -> bool {
    message.starts_with("Capture input:") || message.contains("Error opening input")
}

pub(crate) fn available_space(dir: &Path) -> Result<u64> {
    let stats = rustix::fs::statvfs(dir)?;
    Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
}
