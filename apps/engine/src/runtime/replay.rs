//! Decide when replay needs an explicit restart.
use crate::storage::settings::store_settings;
use anyhow::Result;
use clipp_protocol::Settings;
use std::path::Path;

pub(super) fn restart_failed(
    root: &Path,
    settings: &mut Settings,
    error: anyhow::Error,
) -> anyhow::Error {
    // Reopening the old source would request another grant, or silently
    // restore a remembered display after the user cancelled the picker.
    if !settings.replay_enabled || !crate::capture::replay_policy().requires_grant {
        return error;
    }
    match pause_after_interruption(root, settings) {
        Ok(()) => error.context("Replay paused"),
        Err(save) => error.context(format!(
            "Replay paused, but could not save the change: {save:#}"
        )),
    }
}

pub(super) fn pause_after_interruption(root: &Path, settings: &mut Settings) -> Result<()> {
    // Automatic game capture stays armed between windows. A manually selected
    // source needs an explicit restart after its grant or device disappears.
    if settings.replay_enabled && settings.target != clipp_protocol::AUTO_GAME {
        settings.replay_enabled = false;
        store_settings(root, settings)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::settings::load_settings;

    #[test]
    fn interrupted_replay_requires_an_explicit_restart() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut settings = Settings {
            target: "display:0".into(),
            replay_enabled: true,
            ..Default::default()
        };
        pause_after_interruption(root.path(), &mut settings)?;
        assert!(!settings.replay_enabled);
        assert_eq!(load_settings(root.path())?, settings);

        settings.replay_enabled = true;
        let missing = root.path().join("missing");
        assert!(pause_after_interruption(&missing, &mut settings).is_err());
        assert!(!settings.replay_enabled);
        Ok(())
    }

    #[test]
    fn automatic_game_detection_stays_armed_between_windows() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut settings = Settings {
            target: clipp_protocol::AUTO_GAME.into(),
            replay_enabled: true,
            ..Default::default()
        };
        pause_after_interruption(root.path(), &mut settings)?;
        assert!(settings.replay_enabled);
        assert!(!root.path().join("settings.json").exists());
        Ok(())
    }
}
