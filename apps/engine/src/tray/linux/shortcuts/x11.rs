use super::{ACTIONS, Keys, Trigger};
use crate::runtime::Event;
use anyhow::{Result, ensure};
use std::sync::mpsc::SyncSender;
use tokio::sync::watch;

pub(super) async fn listen(
    keys: Keys,
    events: &SyncSender<Event>,
    rx: &mut watch::Receiver<Keys>,
) -> Result<()> {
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
