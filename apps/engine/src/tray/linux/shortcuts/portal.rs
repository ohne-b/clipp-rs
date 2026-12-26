use super::{ACTIONS, Chord, Keys, Trigger};
use crate::runtime::Event;
use anyhow::{Context, Result, bail};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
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

fn activation(keys: Keys, shortcut: &str) -> Option<Event> {
    keys.into_iter()
        .zip(ACTIONS)
        .find(|(key, (id, _, _))| key.is_some() && *id == shortcut)
        .map(|(_, (_, _, action))| action())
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
        let mut closed = session.receive_closed().await?;
        let mut activated = portal.receive_activated().await?;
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
        if reply.shortcuts().len() < requested.len() {
            let _ = events.try_send(Event::Notice(
                "Some shortcuts were not approved by the desktop".into(),
            ));
        }
        loop {
            let signal = tokio::select! {
                _ = closed.next() => bail!("Desktop shortcut session ended"),
                signal = activated.next() => signal.context("Shortcut service disconnected")?,
            };
            if let Some(event) = activation(keys, signal.shortcut_id()) {
                let _ = events.try_send(event);
            }
        }
    };
    let result = tokio::select! {
        result = listen => result,
        _ = rx.wait_for(|next| *next != keys) => Ok(()),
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
        assert_eq!(trigger(keys[1].unwrap()), "ALT+F7");
        assert!(matches!(activation(keys, "session"), Some(Event::Toggle)));
        assert!(activation(keys, "screenshot").is_none());
        assert!(activation(keys, "unknown").is_none());
    }
}
