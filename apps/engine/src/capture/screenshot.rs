use crate::media_process::{invoke_until, media_command};
use std::{fs, path::Path, time::Duration};

pub(super) fn selector(pinned: Option<&str>, target: &str) -> anyhow::Result<String> {
    match pinned {
        Some(selector) => Ok(selector.into()),
        None => super::windows::selector(target),
    }
}

pub(crate) fn take(ffmpeg: &Path, selector: &str, path: &Path) -> Result<(), String> {
    if path.try_exists().map_err(|error| error.to_string())? {
        return Err("Screenshot staging file already exists".into());
    }
    // Let Windows Graphics Capture choose the native size. Preserve the RGB frame through PNG.
    let graph = format!(
        "gfxcapture={selector}:capture_cursor=0:display_border=1:premultiplied=1,hwdownload,format=bgra,format=rgb24"
    );
    // A static source can wait for another frame during teardown. Stop at the atomic PNG rename.
    let result = invoke_until(
        media_command(ffmpeg)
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
            .arg(path),
        "Windows Graphics Capture",
        Duration::from_secs(5),
        || path.is_file(),
    );
    if path.is_file() {
        return Ok(());
    }
    let _ = fs::remove_file(path.with_extension("part.tmp"));
    result.and(Err("No screenshot frame was captured".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_capture_keeps_its_monitor_when_display_index_changes() {
        let target = "display:4294967295";
        assert!(selector(None, target).is_err());
        assert_eq!(
            selector(Some("hmonitor=42"), target).unwrap(),
            "hmonitor=42"
        );
    }
}
