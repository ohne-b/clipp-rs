use super::{Binding, Selector};
use crate::media_process::{invoke_until, media_command};
use std::{fs, path::Path, time::Duration};

pub(super) fn selector(
    pinned: Option<Selector>,
    target: &str,
    selected: Option<&Binding>,
) -> anyhow::Result<Selector> {
    if let Some(selector) = pinned {
        selector.check()?;
        return Ok(selector);
    }
    Selector::resolve(target, selected)
}

pub(crate) fn take(ffmpeg: &Path, selector: Selector, path: &Path) -> Result<(), String> {
    if path.try_exists().map_err(|error| error.to_string())? {
        return Err("Screenshot staging file already exists".into());
    }
    selector.check().map_err(|e| e.to_string())?;
    // Recovery may publish a .part file even if the engine dies before indexing it.
    let pending = path.with_extension("capture");
    let desktop = super::desktop::select(selector).map_err(|e| e.to_string())?;
    let output = if desktop.is_some() || matches!(selector, Selector::Window(_)) {
        &pending
    } else {
        path
    };
    let mut command = media_command(ffmpeg);
    let graph = match desktop {
        Some(display) => {
            command.args([
                "-init_hw_device",
                &format!("d3d11va=gpu:{}", display.adapter),
                "-filter_hw_device",
                "gpu",
            ]);
            format!(
                "{},hwdownload,format=bgra{},format=rgb24",
                display.source(false, 30),
                display.rotation
            )
        }
        None => format!(
            "gfxcapture={selector}:capture_cursor=0:display_border=0:premultiplied=1,hwdownload,format=bgra,format=rgb24"
        ),
    };
    // A static source can wait for another frame during teardown. Stop at the atomic PNG rename.
    let result = invoke_until(
        command
            .args(["-nostdin", "-v", "error", "-n", "-abort_on", "empty_output"])
            .args(["-filter_complex", &graph, "-frames:v", "1", "-threads", "2"])
            .args([
                "-c:v",
                "png",
                "-f",
                "image2",
                "-update",
                "1",
                "-atomic_writing",
                "1",
            ])
            .arg(output),
        "Screenshot capture",
        Duration::from_secs(5),
        || output.is_file(),
    );
    if output.is_file() {
        if output == pending {
            if let Err(stale) = super::desktop::check(selector, desktop) {
                fs::remove_file(output).map_err(|e| e.to_string())?;
                return Err(stale.to_string());
            }
            crate::storage::publish_new(output, path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let _ = fs::remove_file(output.with_added_extension("tmp"));
    result.and(Err("No screenshot frame was captured".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_game_can_be_saved_without_a_capture_window() {
        let settings = clipp_protocol::Settings {
            target: clipp_protocol::AUTO_GAME.into(),
            replay_enabled: true,
            ..Default::default()
        };
        settings.validate().unwrap();
        assert!(
            selector(None, &settings.target, None)
                .unwrap_err()
                .to_string()
                .contains("Waiting for a recognized game")
        );
    }

    #[test]
    fn active_capture_keeps_its_monitor_when_display_index_changes() {
        let target = "display:4294967295";
        assert!(selector(None, target, None).is_err());
        assert_eq!(
            selector(Some(Selector::Display(42)), target, None).unwrap(),
            Selector::Display(42)
        );
    }
}
