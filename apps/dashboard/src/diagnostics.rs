mod system;
use std::fmt::Write;

use clipp_protocol::{AUTO_GAME, Settings, Status};
use serde_json::Value;

fn recorder(settings: &Settings, capture: &Value) -> String {
    let mut report = String::from("Engine connected\n");
    let target = match settings.target.as_str() {
        AUTO_GAME => "Automatic game",
        t if t.starts_with("window:") => "Window",
        t if t.starts_with("display:") => "Display",
        _ => "Unknown",
    };
    let _ = writeln!(
        report,
        "Source: {target} | Capturing: {} | Recording: {}",
        capture["active"] == true,
        capture["recording"] == true
    );
    let _ = writeln!(
        report,
        "Default video: {}x{} at {} FPS, {} kbps",
        settings.width, settings.height, settings.fps, settings.bitrate_kbps
    );
    let _ = writeln!(report, "Replay enabled: {}", settings.replay_enabled);
    if let Some(seconds) = capture["effective_replay_seconds"].as_u64() {
        let _ = writeln!(report, "Replay length: {seconds} s");
    }
    if capture["active"] == true {
        if let Some(name @ ("nvenc" | "software" | "amf" | "qsv")) = capture["encoder"].as_str() {
            let _ = writeln!(report, "Active encoder: {name}");
        }
        if capture["backend"] == "wgc" {
            report.push_str("Windows Graphics Capture\n");
        }
        if capture["source_stalled"] == true {
            report.push_str("Source stalled\n");
        }
        if let Some(seconds) = capture["buffered_seconds"].as_u64() {
            let _ = writeln!(report, "Buffered: {seconds} s");
        }
        if let (Some(frames), Some(dropped)) = (
            capture["frames"].as_u64(),
            capture["dropped_frames"].as_u64(),
        ) {
            let _ = writeln!(report, "Frames: {frames} | Dropped: {dropped}");
        }
    }
    let _ = writeln!(
        report,
        "Default system audio: {} | Microphone: {}",
        !settings.desktop_audio.is_empty(),
        !settings.microphone.is_empty()
    );
    let _ = writeln!(
        report,
        "Replay shortcut assigned: {}",
        !settings.save_hotkey.is_empty()
    );
    if capture["storage_disconnected"] == true {
        report.push_str("Library drive disconnected\n");
    } else if let Some(bytes) = capture["available_bytes"].as_u64() {
        let _ = writeln!(
            report,
            "Free library space: {:.1} GiB",
            bytes as f64 / 1073741824.0
        );
    }
    report
}

fn snapshot() -> String {
    let Some(status) = clipp_protocol::request(&clipp_protocol::Command::Status)
        .ok()
        .and_then(|value| serde_json::from_value::<Status>(value).ok())
    else {
        return "Engine status unavailable\n".into();
    };
    let mut report = recorder(&status.settings, &status.capture);
    if let Some(encoding) = status.encoding {
        let _ = writeln!(report, "Default format: {:?}", encoding.format);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorder_omits_titles_paths_devices_and_shortcuts() {
        let settings = Settings {
            target: "window:private".into(),
            microphone: "private".into(),
            save_hotkey: "private".into(),
            ..Default::default()
        };
        let mut capture = serde_json::json!({"active":true,"game":"private","encoder":"private","library_folder":"private","frames":25,"dropped_frames":2});
        let text = recorder(&settings, &capture);
        assert!(text.contains("Window") && text.contains("Dropped: 2"));
        assert!(!text.contains("private"));
        capture["encoder"] = "nvenc".into();
        assert!(recorder(&settings, &capture).contains("Active encoder: nvenc"));
    }
}
