use super::super::{Chord, Keys, Trigger};
use crate::{linux::portal_runtime, runtime::Event};
use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use futures_util::StreamExt;
use std::sync::mpsc::SyncSender;
use tokio::sync::watch;

type Action = (&'static str, &'static str, fn() -> Event);
const ACTIONS: [Action; 6] = [
    ("save", "Save replay", || Event::Save),
    ("session", "Start or stop recording", || Event::Toggle),
    ("bookmark", "Bookmark recording", || Event::Bookmark),
    ("clip", "Save replay and bookmark", || {
        Event::SaveAndBookmark
    }),
    ("screenshot", "Take screenshot", || Event::Screenshot),
    ("alternate", "Save alternate replay", || {
        Event::AlternateReplay
    }),
];

pub(super) struct Shortcuts {
    keys: watch::Sender<Keys>,
}

impl Shortcuts {
    pub fn start(events: SyncSender<Event>) -> Result<Self> {
        let (keys, mut rx) = watch::channel(Keys::default());
        portal_runtime()?.spawn(async move {
            while rx.changed().await.is_ok() {
                let keys = *rx.borrow_and_update();
                if keys == Keys::default() {
                    continue;
                }
                let mut changes = rx.clone();
                let result = if crate::linux::wayland() {
                    portal(keys, &events, &mut changes).await
                } else {
                    x11(keys, &events, &mut changes).await
                };
                if let Err(e) = result {
                    let _ = events.try_send(Event::Notice(format!("Shortcut error: {e:#}")));
                }
            }
        });
        Ok(Self { keys })
    }
    pub fn bind(&self, next: Keys) {
        self.keys.send_if_modified(|keys| {
            if next == *keys {
                return false;
            }
            *keys = next;
            true
        });
    }
}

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

async fn portal(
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

async fn x11(keys: Keys, events: &SyncSender<Event>, rx: &mut watch::Receiver<Keys>) -> Result<()> {
    use std::os::fd::AsFd;
    use x11rb::{
        connection::Connection,
        protocol::{Event as XEvent, xproto::*},
    };
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let first = x.setup().min_keycode;
    let map = x
        .get_keyboard_mapping(first, x.setup().max_keycode - first + 1)?
        .reply()?;
    let mut bound = Vec::new();
    for (key, (_, description, action)) in keys.into_iter().zip(ACTIONS) {
        let Some(key) = key else { continue };
        let sym = match key.trigger {
            Trigger::Function(n) => 0xffbd + u32::from(n),
            Trigger::Key(c) => u32::from(c.to_ascii_lowercase()),
        };
        let Some(offset) = map
            .keysyms
            .chunks(usize::from(map.keysyms_per_keycode))
            .position(|group| group.first() == Some(&sym))
        else {
            let _ = events.try_send(Event::Notice(format!(
                "Shortcut error: {description} is unavailable on this keyboard"
            )));
            continue;
        };
        let code = first + u8::try_from(offset)?;
        let mut mods = ModMask::default();
        for (enabled, mask) in [
            (key.control, ModMask::CONTROL),
            (key.alt, ModMask::M1),
            (key.shift, ModMask::SHIFT),
            (key.super_key, ModMask::M4),
        ] {
            if enabled {
                mods |= mask
            }
        }
        // Only grab the configured combination, including Caps/Num Lock variants.
        let mut success = false;
        for extra in [
            ModMask::default(),
            ModMask::LOCK,
            ModMask::M2,
            ModMask::LOCK | ModMask::M2,
        ] {
            success |= x
                .grab_key(
                    false,
                    root,
                    mods | extra,
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?
                .check()
                .is_ok();
        }
        if success {
            bound.push((code, u16::from(mods), action))
        } else {
            let _ = events.try_send(Event::Notice(format!(
                "Shortcut error: {description} is already in use"
            )));
        }
    }
    ensure!(
        !bound.is_empty(),
        "No keyboard shortcuts could be registered"
    );
    // SAFETY: this task exclusively owns the connection, and the borrowed
    // socket stays open until the registration has been dropped.
    let fd = unsafe { tokio::io::unix::AsyncFd::register(x.stream().as_fd()) }
        .map_err(std::io::Error::from)?;
    let mut released = None;
    loop {
        while let Some(event) = x.poll_for_event()? {
            match event {
                XEvent::KeyRelease(e) => released = Some((e.detail, e.time)),
                XEvent::KeyPress(e) if released != Some((e.detail, e.time)) => {
                    let mods = u16::from(e.state) & 0xff & !u16::from(ModMask::LOCK | ModMask::M2);
                    if let Some((_, _, action)) =
                        bound.iter().find(|(k, m, _)| *k == e.detail && *m == mods)
                    {
                        let _ = events.try_send(action());
                    }
                }
                _ => {}
            }
        }
        tokio::select! {
            ready = fd.readable() => ready?.clear_ready(),
            _ = rx.wait_for(|next| *next != keys) => return Ok(()),
        }
    }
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
