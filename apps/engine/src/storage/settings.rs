use anyhow::{Context, Result, ensure};
use clipp_protocol::Settings;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

// Store the desktop alongside its settings in the same atomic replacement.
// The v1 settings on the command socket keep their existing strict schema.
#[cfg(target_os = "linux")]
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Saved<T> {
    capture_desktop: Option<crate::linux::Desktop>,
    #[serde(flatten)]
    settings: T,
}

pub(crate) fn restore_settings(root: &Path) -> Result<(Settings, Option<&'static str>)> {
    let path = root.join("settings.json");
    match fs::File::open(&path) {
        Ok(file) => {
            ensure!(
                file.metadata()?.len() < 64 * 1024,
                "Settings file is too large"
            );
            let mut s = String::new();
            file.take(64 * 1024).read_to_string(&mut s)?;
            let json = s.strip_prefix('\u{feff}').unwrap_or(&s);
            #[cfg(target_os = "linux")]
            {
                let mut saved: Saved<Settings> =
                    serde_json::from_str(json).context("Invalid settings.json")?;
                saved.settings.validate()?;
                let notice = crate::linux::Desktop::current()
                    .restore(saved.capture_desktop, &mut saved.settings);
                Ok((saved.settings, notice))
            }
            #[cfg(windows)]
            {
                let settings: Settings =
                    serde_json::from_str(json).context("Invalid settings.json")?;
                settings.validate()?;
                Ok((settings, None))
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Settings::default(), None)),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
pub(crate) fn load_settings(root: &Path) -> Result<Settings> {
    Ok(restore_settings(root)?.0)
}

pub(crate) fn store_settings(root: &Path, settings: &Settings) -> Result<()> {
    let tmp = root.join("settings.tmp");
    #[cfg(target_os = "linux")]
    let settings = &Saved {
        capture_desktop: Some(crate::linux::Desktop::current()),
        settings,
    };
    let bytes = serde_json::to_vec_pretty(settings)?;
    ensure!(
        bytes.len() < 64 * 1024,
        "Recording settings are too large to save"
    );
    let mut file = fs::File::create(&tmp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, root.join("settings.json"))?;
    Ok(())
}

#[test]
fn settings_accept_a_utf8_bom_without_relaxing_validation() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("settings.json");
    fs::write(&path, "\u{feff} {\r\n  \"fps\": 25\r\n}\r\n")?;
    let settings = load_settings(root.path())?;
    assert_eq!(settings.fps, 25);
    store_settings(root.path(), &settings)?;
    assert_eq!(load_settings(root.path())?, settings);

    for invalid in [
        r#"{"fps":25,"fps":30}"#,
        r#"{"fps":0}"#,
        r#"{"unknown_recording_option":true}"#,
    ] {
        let contents = format!("\u{feff}{invalid}");
        fs::write(&path, &contents)?;
        assert!(load_settings(root.path()).is_err(), "Accepted {invalid}");
        assert_eq!(fs::read_to_string(&path)?, contents);
    }
    Ok(())
}

#[test]
fn dashboard_acceleration_is_off_for_old_settings_and_survives_a_restart() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut settings = Settings::default();
    store_settings(root.path(), &settings)?;
    let legacy = fs::read_to_string(root.path().join("settings.json"))?;
    assert!(!legacy.contains("dashboard_hardware_acceleration"));
    assert_eq!(
        load_settings(root.path())?.dashboard_hardware_acceleration,
        None
    );
    for value in [Some(true), None] {
        settings.dashboard_hardware_acceleration = value;
        store_settings(root.path(), &settings)?;
        assert_eq!(load_settings(root.path())?, settings);
    }
    Ok(())
}

#[test]
fn theme_survives_a_restart_and_can_be_reset() -> Result<()> {
    use clipp_protocol::AppTheme;

    let root = tempfile::tempdir()?;
    let mut settings = load_settings(root.path())?;
    for theme in [Some(AppTheme::OhneB), Some(AppTheme::Oled), None] {
        settings.theme = theme;
        store_settings(root.path(), &settings)?;
        assert_eq!(load_settings(root.path())?, settings);
    }
    Ok(())
}

#[test]
fn trash_retention_defaults_to_thirty_days_and_persists_never() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("settings.json"), "{}")?;
    let mut settings = load_settings(dir.path())?;
    assert_eq!(settings.retention_days(), 30);
    for days in [7, 14, 30, 0] {
        settings.trash_retention_days = Some(days);
        store_settings(dir.path(), &settings)?;
        assert_eq!(load_settings(dir.path())?.retention_days(), days);
    }
    settings.trash_retention_days = Some(1);
    assert!(settings.validate().is_err());
    Ok(())
}
