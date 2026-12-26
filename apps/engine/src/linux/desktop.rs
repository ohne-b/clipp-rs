//! A display index on X11 and a portal choice on Wayland are unrelated.
use clipp_protocol::{AUTO_GAME, Settings};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Desktop {
    Wayland,
    X11,
}

impl Desktop {
    pub fn current() -> Self {
        let wayland = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|s| !s.is_empty()));
        // A service may inherit DISPLAY for XWayland without the socket name.
        if wayland
            || std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland"))
        {
            Self::Wayland
        } else {
            Self::X11
        }
    }

    pub fn restore(self, saved: Option<Self>, settings: &mut Settings) -> Option<&'static str> {
        let target = settings.target.as_str();
        let replacement = match self {
            Self::Wayland if target.starts_with("window:") || target == AUTO_GAME => {
                Some("portal:window")
            }
            Self::Wayland if target.starts_with("display:") && target != "display:0" => {
                Some("display:0")
            }
            Self::X11 if target == "portal:window" => Some("window:0"),
            _ => None,
        };
        // Older settings cannot tell us which desktop granted display:0.
        let ambiguous = target == "display:0" && saved.is_none();
        let changed = saved.is_some_and(|desktop| desktop != self);
        if let Some(target) = replacement {
            settings.target = target.into();
        } else if !settings.replay_enabled || !(changed || ambiguous) {
            return None;
        }
        settings.replay_enabled = false;
        Some("Check the capture source for this desktop before turning Replay on")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Desktop::*;

    #[test]
    fn replay_requires_the_desktop_that_selected_the_display() {
        for desktop in [X11, Wayland] {
            for saved in [None, Some(X11), Some(Wayland)] {
                let mut settings = Settings {
                    replay_enabled: true,
                    ..Default::default()
                };
                let notice = desktop.restore(saved, &mut settings);
                assert_eq!(settings.replay_enabled, saved == Some(desktop));
                assert_eq!(notice.is_some(), !settings.replay_enabled);
            }
        }
    }

    #[test]
    fn window_and_game_choices_never_become_display_capture() {
        for (desktop, old, target) in [
            (Wayland, "window:7", "portal:window"),
            (Wayland, AUTO_GAME, "portal:window"),
            (Wayland, "display:2", "display:0"),
            (X11, "portal:window", "window:0"),
        ] {
            let mut settings = Settings {
                target: old.into(),
                replay_enabled: true,
                ..Default::default()
            };
            assert!(desktop.restore(None, &mut settings).is_some());
            assert!(!settings.replay_enabled);
            assert_eq!(settings.target, target);
        }
    }
}
