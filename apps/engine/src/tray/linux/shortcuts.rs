mod portal;
mod x11;

use super::super::{Chord, Keys, Trigger};
use crate::{linux::portal_runtime, runtime::Event};
use anyhow::Result;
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
                    portal::listen(keys, &events, &mut changes).await
                } else {
                    x11::listen(keys, &events, &mut changes).await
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
