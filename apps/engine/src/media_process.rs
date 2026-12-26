#[cfg(windows)]
pub(crate) use clipp_protocol::media::supervise;
pub(crate) use clipp_protocol::media::{media_command, media_dir};
use clipp_protocol::media::{read_limited, run_media};
use std::{process::Command, time::Duration};

pub(crate) fn invoke(
    command: &mut Command,
    name: &str,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    invoke_until(command, name, timeout, || false)
}

pub(crate) fn mp4_metadata(command: &mut Command, game: Option<&str>) {
    let flags = if let Some(game) = game {
        command.args(["-metadata", &format!("clipp_game={game}")]);
        "+faststart+use_metadata_tags"
    } else {
        "+faststart"
    };
    command.args(["-movflags", flags]);
}

pub(crate) fn invoke_until(
    command: &mut Command,
    name: &str,
    timeout: Duration,
    completed: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    run_media(command, name, timeout, completed, |stdout| {
        read_limited(stdout, 32 * 1024)
    })
}
