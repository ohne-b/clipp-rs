mod audio;
mod desktop;
mod encoding;
mod offers;
mod process;
pub(crate) mod screenshot;
mod sources;
mod target;
mod worker;

use super::games;
use anyhow::{Result, ensure};
use clipp_protocol::{Settings, Sources};
pub(super) use process::Encoder;
pub(crate) use sources::{GameFinder, available_space};
use std::path::Path;
pub use worker::worker;
pub(crate) use {
    offers::WindowOffers,
    target::{Binding, Selector},
};

pub(crate) fn replay_policy() -> super::ReplayPolicy {
    super::ReplayPolicy {
        pause_on_source_loss: false,
        requires_grant: false,
    }
}

pub(super) fn sources(
    offers: &WindowOffers,
    selected: Option<&Binding>,
    root: &Path,
    settings: &Settings,
) -> Result<Sources> {
    Ok(Sources {
        targets: sources::targets(offers, selected, root, settings)?,
        desktop_audio: audio::choices(true),
        microphones: audio::choices(false),
        audio_applications: audio::active_applications().unwrap_or_default(),
    })
}

pub(super) fn prepare(tools: &Path, selector: Selector, _settings: &Settings) -> Result<Selector> {
    let tool = tools.join(clipp_protocol::media::executable("ffmpeg"));
    ensure!(
        tool.is_file()
            && tools
                .join(clipp_protocol::media::executable("ffprobe"))
                .is_file()
            && tools.join("clipp-media.dll").is_file(),
        "Missing media tools. Run scripts/fetch-media.ps1"
    );

    Ok(selector)
}

pub(super) fn candidates(settings: &Settings) -> Vec<&str> {
    let format = settings.encoding.unwrap_or_default().format;
    match settings.encoder.as_str() {
        "auto" if format.hdr() => vec!["nvenc", "amf", "qsv", "software"],
        "auto" => vec!["nvenc", "nvenc-nv12", "amf", "amf-nv12", "qsv", "software"],
        "nvenc" if !format.hdr() => vec!["nvenc", "nvenc-nv12"],
        _ => vec![settings.encoder.as_str()],
    }
}

pub(super) fn source_failure(message: &str) -> bool {
    message.contains("WASAPI")
        || message.contains("Audio endpoint")
        || message.starts_with("No frames")
}

pub(super) fn backend(_selector: Selector) -> &'static str {
    "wgc"
}
