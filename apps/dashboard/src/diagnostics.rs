mod system;

use crate::{Dashboard, Store};
use arboard::SetExtWindows;
use clipp_protocol::{AUTO_GAME, Settings, Status};
use serde_json::Value;
use slint::ComponentHandle;
use std::fmt::Write;

pub(crate) fn attach(ui: &Dashboard) {
    let weak = ui.as_weak();
    ui.global::<Store>().on_view_diagnostics(move || {
        let Some(ui) = weak.upgrade() else { return };
        let store = ui.global::<Store>();
        if store.get_diagnostics_busy() || store.get_diagnostics_open() {
            return;
        }
        store.set_diagnostics_open(true);
        store.set_diagnostics_busy(true);

        let target = ui.as_weak();
        if std::thread::Builder::new()
            .name("diagnostics".into())
            .spawn(move || {
                let mut report = format!("clipp-rs {}\n{}", env!("CARGO_PKG_VERSION"), snapshot());
                system::append_to(&mut report);
                let _ = target.upgrade_in_event_loop(move |ui| {
                    let store = ui.global::<Store>();
                    store.set_diagnostics_busy(false);
                    if store.get_diagnostics_open() {
                        store.set_diagnostic_text(report.trim_end().into());
                    }
                });
            })
            .is_err()
        {
            store.set_diagnostics_busy(false);
            store
                .set_diagnostic_feedback("Could not read diagnostics. Close and try again.".into());
        }
    });
    let weak = ui.as_weak();
    ui.global::<Store>().on_copy_diagnostics(move || {
        let Some(ui) = weak.upgrade() else { return };
        let store = ui.global::<Store>();
        let text = store.get_diagnostic_text();
        if !store.get_diagnostics_open() || text.is_empty() {
            return;
        }
        let result = arboard::Clipboard::new().and_then(|mut clipboard| {
            clipboard
                .set()
                .exclude_from_history()
                .exclude_from_cloud()
                .text(text.as_str())
        });
        store.set_diagnostic_feedback(
            if result.is_ok() {
                "Copied"
            } else {
                "Copy incomplete. Check your clipboard."
            }
            .into(),
        );
    });
}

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
    if capture["active_preset"].is_string() {
        let mode = match capture["preset_mode"].as_str() {
            Some("session") => "Session",
            Some("off") => "Recording disabled",
            Some("clips") => "Clips",
            _ => "Active",
        };
        let _ = writeln!(report, "Game override: {mode}");
        // The engine sends a display label. Only report its numeric components.
        if let Some((height, fps)) = capture["effective_quality"]
            .as_str()
            .and_then(|s| s.strip_suffix(" FPS"))
            .and_then(|s| s.split_once("p \u{b7} "))
            && let (Ok(height), Ok(fps)) = (height.parse::<u32>(), fps.parse::<u32>())
        {
            let _ = writeln!(report, "Effective quality: {height}p at {fps} FPS");
        }
    }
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
            if let Some(duplicates) = capture["duplicated_frames"].as_u64().filter(|n| *n > 0) {
                let _ = writeln!(report, "Duplicated frames: {duplicates}");
            }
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
    let _ = writeln!(report, "Installed: {}", status.update.installed);
    if let Some(options) = status.recording_options {
        let _ = writeln!(
            report,
            "Default mix: system {}% | Mic {}% | Mono mic: {}",
            options.system_volume, options.mic_volume, options.mono_mic
        );
    }
    if let Some(prefs) = status.preferences {
        let _ = writeln!(
            report,
            "Separate audio tracks: {} | Push to talk: {}",
            prefs.separate_tracks,
            prefs.talk_key != 0
        );
        if prefs.budget_gib > 0 {
            let _ = writeln!(report, "Storage budget: {} GiB", prefs.budget_gib);
        }
    }
    if let Some(encoding) = status.encoding {
        let _ = writeln!(
            report,
            "Video: {:?} | Audio: {} kbps | Noise suppression: {}",
            encoding.format,
            encoding.audio.kbps(),
            encoding.suppress_mic_noise
        );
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
        let mut capture = serde_json::json!({
            "active": true, "game": "private", "encoder": "private",
            "library_folder": "private", "frames": 25, "dropped_frames": 2
        });
        let text = recorder(&settings, &capture);
        assert!(text.contains("Window") && text.contains("Dropped: 2"));
        assert!(!text.contains("private"));
        capture["active_preset"] = "private".into();
        capture["preset_mode"] = "session".into();
        capture["effective_quality"] = "720p \u{b7} 120 FPS".into();
        capture["duplicated_frames"] = 3.into();
        let text = recorder(&settings, &capture);
        assert!(text.contains("720p at 120 FPS") && text.contains("Duplicated frames: 3"));
        assert!(!text.contains("private"));
        capture["encoder"] = "nvenc".into();
        assert!(recorder(&settings, &capture).contains("Active encoder: nvenc"));
    }
}

#[test]
fn diagnostics_are_closed_by_default_and_cleared_on_navigation() -> anyhow::Result<()> {
    use slint::platform::{
        Platform, PlatformError, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    };
    use std::rc::Rc;
    struct Headless(Rc<MinimalSoftwareWindow>);
    impl Platform for Headless {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.0.clone())
        }
    }
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window))).unwrap();
    let ui = Dashboard::new()?;
    let store = ui.global::<Store>();
    store.set_page(3);
    store.set_settings_section(crate::SettingsSection::About);
    ui.show()?;
    slint::platform::update_timers_and_animations();
    assert!(!store.get_diagnostics_open());
    assert!(store.get_diagnostic_text().is_empty());
    store.set_diagnostics_open(true);
    store.set_diagnostic_text("Local snapshot".into());
    store.set_diagnostic_feedback("Copied".into());
    store.set_page(0);
    slint::platform::update_timers_and_animations();
    assert!(!store.get_diagnostics_open());
    assert!(store.get_diagnostic_text().is_empty());
    assert!(store.get_diagnostic_feedback().is_empty());
    Ok(())
}
