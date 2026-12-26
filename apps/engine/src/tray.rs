#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::{Tray, recording_sound, spawn};
#[cfg(windows)]
pub(crate) use windows::recording_sound;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::Tray;
#[cfg(windows)]
pub use windows::spawn;

use anyhow::{Context, Result, bail, ensure};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Trigger {
    Key(u8),
    Function(u8),
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Chord {
    control: bool,
    alt: bool,
    shift: bool,
    super_key: bool,
    trigger: Trigger,
}

// Slots for replay, session, bookmark, shared replay/bookmark, screenshot and alternate replay.
type Keys = [Option<Chord>; 6];

fn chord(s: &str) -> Result<Option<Chord>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    let (mut control, mut alt, mut shift, mut super_key) = (false, false, false, false);
    let mut key = None;
    for part in s.split('+') {
        let part = part.trim().to_ascii_uppercase();
        let modifier = match part.as_str() {
            "CTRL" | "CONTROL" => Some(&mut control),
            "ALT" => Some(&mut alt),
            "SHIFT" => Some(&mut shift),
            "WIN" | "SUPER" => Some(&mut super_key),
            _ => None,
        };
        if let Some(flag) = modifier {
            ensure!(!*flag, "Duplicate modifier");
            *flag = true;
            continue;
        }
        let trigger = if part.len() == 1 && part.as_bytes()[0].is_ascii_alphanumeric() {
            Trigger::Key(part.as_bytes()[0])
        } else if let Some(n) = part
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| (1..=24).contains(n) && *n != 12)
        {
            Trigger::Function(n)
        } else {
            bail!("Use Ctrl, Alt, Shift or Win with a letter, digit or F-key (F12 is reserved)")
        };
        ensure!(
            key.replace(trigger).is_none(),
            "Use one non-modifier per shortcut"
        );
    }
    Ok(Some(Chord {
        control,
        alt,
        shift,
        super_key,
        trigger: key.context("Shortcut needs a key")?,
    }))
}
pub fn validate(save: &str, session: &str, bookmark: &str, screenshot: &str) -> Result<Keys> {
    let (save, session, bookmark, screenshot) = (
        chord(save)?,
        chord(session)?,
        chord(bookmark)?,
        chord(screenshot)?,
    );
    ensure!(
        session.is_none() || (session != save && session != bookmark),
        "Choose a separate shortcut for starting and stopping a session"
    );
    ensure!(
        screenshot.is_none() || ![save, session, bookmark].contains(&screenshot),
        "Choose a separate screenshot shortcut"
    );
    if save.is_some() && save == bookmark {
        Ok([None, session, None, save, screenshot, None])
    } else {
        Ok([save, session, bookmark, None, screenshot, None])
    }
}

fn bindings(settings: &clipp_protocol::Settings) -> Result<Keys> {
    let mut keys = validate(
        &settings.save_hotkey,
        &settings.session_hotkey,
        &settings.bookmark_hotkey,
        settings.screenshot_hotkey.as_deref().unwrap_or_default(),
    )?;
    if let Some(p) = &settings.preferences {
        let alt = chord(&p.alternate_key)?;
        ensure!(
            alt.is_none() || !keys[..5].contains(&alt),
            "Choose a separate alternate replay shortcut"
        );
        keys[5] = alt;
    }

    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bindings() {
        assert_eq!(
            chord("Ctrl+Alt+F8").unwrap(),
            Some(Chord {
                control: true,
                alt: true,
                trigger: Trigger::Function(8),
                shift: false,
                super_key: false
            })
        );
        assert!(validate("F8", "f8", "", "").is_err());
        assert!(validate("", "alt+f7", "F7 + ALT", "").is_err());
        assert!(validate("F8", "f8", "F8", "").is_err());
        assert!(validate("f7", "", "", "F7").is_err());
        assert!(validate("F8", "Alt+F7", "F8", "f8").is_err());
        assert!(chord("Ctrl+Shift").is_err());
        assert_eq!(validate("", "", "", "").unwrap(), Keys::default());
    }

    #[test]
    fn shared_shortcut_uses_one_registration() {
        let f8 = chord("F8").unwrap();
        let session = chord("Alt+F7").unwrap();
        assert_eq!(
            validate("F8", "Alt+F7", " f8 ", "F7").unwrap(),
            [None, session, None, f8, chord("F7").unwrap(), None]
        );
        assert_eq!(
            validate("F8", "", "Alt+F7", "").unwrap(),
            [f8, None, session, None, None, None]
        );
        assert_eq!(
            validate("", "Alt+F7", "F8", "").unwrap(),
            [None, session, f8, None, None, None]
        );
        assert_eq!(
            validate("F8", "Alt+F7", "", "").unwrap(),
            [f8, session, None, None, None, None]
        );
    }
}
