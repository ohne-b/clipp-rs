use super::{ACTIONS, Chord, Keys, Trigger};
use crate::runtime::Event;
use anyhow::{Context, Result, bail};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::wire::{OwnedObjectPath, as_variant::to_owned_variant};
use futures_util::StreamExt;
use std::sync::mpsc::SyncSender;
use tokio::sync::watch;

fn trigger(chord: Chord) -> String {
    let mut name = String::new();
    for (enabled, prefix) in [
        (chord.control, "CTRL+"),
        (chord.alt, "ALT+"),
        (chord.shift, "SHIFT+"),
        (chord.super_key, "LOGO+"),
    ] {
        if enabled {
            name.push_str(prefix)
        }
    }
    match chord.trigger {
        Trigger::Key(key) => name.push(char::from(key.to_ascii_lowercase())),
        Trigger::Function(n) => name.push_str(&format!("F{n}")),
    }
    name
}

struct Bindings {
    session: OwnedObjectPath,
    requested: Keys,
    approved: Keys,
}

impl Bindings {
    fn update<'a>(&mut self, session: &str, ids: impl Iterator<Item = &'a str>) {
        if self.session.as_str() != session {
            return;
        }
        self.approved = Keys::default();
        for id in ids {
            if let Some(slot) = ACTIONS.iter().position(|action| action.0 == id) {
                self.approved[slot] = self.requested[slot];
            }
        }
    }

    fn activation(&self, session: &str, shortcut: &str) -> Option<Event> {
        if self.session.as_str() != session {
            return None;
        }
        self.approved
            .into_iter()
            .zip(ACTIONS)
            .find(|(key, (id, _, _))| key.is_some() && *id == shortcut)
            .map(|(_, (_, _, action))| action())
    }
}

pub(super) async fn listen(
    keys: Keys,
    events: &SyncSender<Event>,
    rx: &mut watch::Receiver<Keys>,
) -> Result<()> {
    let portal = GlobalShortcuts::new()
        .await
        .context("The desktop does not offer global shortcuts")?;
    let session = portal.create_session(Default::default()).await?;
    let listen = async {
        // ashpd serializes a Session as its D-Bus object path. The portal's
        // activation stream can outlive a binding change on this connection.
        let path: OwnedObjectPath = to_owned_variant(&session)?.try_into()?;
        let mut closed = session.receive_closed().await?;
        let mut activated = portal.receive_activated().await?;
        let mut changed = portal.receive_shortcuts_changed().await?;
        let requested: Vec<_> = keys
            .into_iter()
            .zip(ACTIONS)
            .filter_map(|(key, (id, label, _))| {
                Some(NewShortcut::new(id, label).preferred_trigger(trigger(key?).as_str()))
            })
            .collect();
        let reply = portal
            .bind_shortcuts(&session, &requested, None, Default::default())
            .await?
            .response()?;
        let mut bindings = Bindings {
            session: path.clone(),
            requested: keys,
            approved: Keys::default(),
        };
        bindings.update(path.as_str(), reply.shortcuts().iter().map(|s| s.id()));
        if bindings.approved != keys {
            let _ = events.try_send(Event::Notice(
                "Some shortcuts were not approved by the desktop".into(),
            ));
        }
        loop {
            let signal = tokio::select! {
                biased;
                _ = closed.next() => bail!("Desktop shortcut session ended"),
                change = changed.next() => {
                    let change = change.context("Shortcut service disconnected")?;
                    bindings.update(
                        change.session_handle().as_str(),
                        change.shortcuts().iter().map(|s| s.id()),
                    );
                    continue;
                }
                signal = activated.next() => signal.context("Shortcut service disconnected")?,
            };
            if let Some(event) =
                bindings.activation(signal.session_handle().as_str(), signal.shortcut_id())
            {
                let _ = events.try_send(event);
            }
        }
    };
    let result = tokio::select! {
        biased;
        _ = rx.wait_for(|next| *next != keys) => Ok(()),
        result = listen => result,
    };
    let _ = session.close().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tray::chord;

    #[test]
    fn portal_activations_only_dispatch_current_bindings() {
        let mut keys = Keys::default();
        keys[1] = chord("Alt+F7").unwrap();
        keys[4] = chord("F7").unwrap();
        assert_eq!(trigger(keys[1].unwrap()), "ALT+F7");
        let mut bindings = Bindings {
            session: "/current".try_into().unwrap(),
            requested: keys,
            approved: Keys::default(),
        };
        bindings.update("/current", ["session", "unknown", "save"].into_iter());
        bindings.update("/old", ["screenshot"].into_iter());
        assert!(matches!(
            bindings.activation("/current", "session"),
            Some(Event::Toggle)
        ));
        assert!(bindings.activation("/old", "session").is_none());
        assert!(bindings.activation("/current", "screenshot").is_none());
        assert!(bindings.activation("/current", "unknown").is_none());
        assert!(bindings.activation("/current", "save").is_none());
        bindings.update("/current", ["screenshot"].into_iter());
        assert!(bindings.activation("/current", "session").is_none());
        assert!(matches!(
            bindings.activation("/current", "screenshot"),
            Some(Event::Screenshot)
        ));
    }
}
