use super::{ACTIONS, Chord, Keys, Trigger};
use crate::runtime::Event;
use anyhow::{Result, ensure};
use std::{os::fd::AsFd, sync::mpsc::SyncSender};
use tokio::sync::watch;
use x11rb::{
    connection::Connection,
    protocol::{Event as XEvent, xproto::*},
    rust_connection::RustConnection,
};
use xkeysym::key;

struct Keyboard {
    symbols: [Keysym; 256],
    locks: u16,
    alt: u16,
    logo: u16,
}

impl Keyboard {
    fn read(x: &RustConnection) -> Result<Self> {
        let first = x.setup().min_keycode;
        let map = x.get_keyboard_mapping(first, x.setup().max_keycode - first + 1)?;
        let modifiers = x.get_modifier_mapping()?;
        let map = map.reply()?;
        ensure!(map.keysyms_per_keycode != 0, "Empty X11 keyboard map");
        let mut symbols = [0; 256];
        let groups = map.keysyms.chunks(usize::from(map.keysyms_per_keycode));
        for (symbol, group) in symbols[usize::from(first)..].iter_mut().zip(groups) {
            *symbol = group[0];
        }
        Ok(Self::new(symbols, &modifiers.reply()?))
    }

    fn new(symbols: [Keysym; 256], modifiers: &GetModifierMappingReply) -> Self {
        let mut map = Self {
            symbols,
            locks: 0,
            alt: 0,
            logo: 0,
        };
        let width = usize::from(modifiers.keycodes_per_modifier()).max(1);
        for (slot, codes) in modifiers.keycodes.chunks(width).enumerate() {
            for code in codes {
                let mask = 1 << slot;
                match map.symbols[usize::from(*code)] {
                    key::Caps_Lock | key::Shift_Lock | key::Num_Lock | key::Scroll_Lock => {
                        map.locks |= mask
                    }
                    key::Alt_L | key::Alt_R => map.alt |= mask,
                    key::Super_L | key::Super_R => map.logo |= mask,
                    _ => {}
                }
            }
        }
        // Never ignore an active shortcut modifier on an overlapping keymap.
        map.locks &= !(map.alt | map.logo | u16::from(ModMask::CONTROL | ModMask::SHIFT));
        map
    }

    fn resolve(&self, chord: Chord) -> Option<(Keycode, u16)> {
        let sym = match chord.trigger {
            Trigger::Function(n) => key::F1 + u32::from(n) - 1,
            Trigger::Key(c) => u32::from(c.to_ascii_lowercase()),
        };
        let code = self.symbols.iter().position(|&s| s == sym)?;
        let mut mods = 0;
        for (enabled, mask) in [
            (chord.control, u16::from(ModMask::CONTROL)),
            (chord.shift, u16::from(ModMask::SHIFT)),
            (chord.alt, self.alt),
            (chord.super_key, self.logo),
        ] {
            if enabled {
                if !mask.is_power_of_two() || mods & mask != 0 {
                    return None;
                }
                mods |= mask;
            }
        }
        Some((code as Keycode, mods))
    }

    fn lock_variants(&self) -> impl Iterator<Item = u16> {
        (0..=self.locks).filter(|mask| mask & !self.locks == 0)
    }
}

type Binding = (Keycode, u16, fn() -> Event);

fn register(
    x: &RustConnection,
    root: Window,
    keys: Keys,
    events: &SyncSender<Event>,
) -> Result<Vec<Binding>> {
    let keyboard = Keyboard::read(x)?;
    let mut bound = Vec::new();
    for (key, (_, description, action)) in keys.into_iter().zip(ACTIONS) {
        let Some(key) = key else { continue };
        let Some((code, mods)) = keyboard.resolve(key) else {
            let _ = events.try_send(Event::Notice(format!(
                "Shortcut error: {description} is unavailable on this keyboard"
            )));
            continue;
        };
        let mut conflict = false;
        for extra in keyboard.lock_variants() {
            let mask = mods | extra;
            if x.grab_key(
                false,
                root,
                mask.into(),
                code,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )?
            .check()
            .is_ok()
            {
                bound.push((code, mask, action));
            } else {
                conflict = true;
            }
        }
        if conflict {
            let _ = events.try_send(Event::Notice(format!(
                "Shortcut error: {description} is already in use"
            )));
        }
    }
    Ok(bound)
}

pub(super) async fn listen(
    keys: Keys,
    events: &SyncSender<Event>,
    rx: &mut watch::Receiver<Keys>,
) -> Result<()> {
    let (x, screen) = x11rb::connect(None)?;
    let root = x.setup().roots[screen].root;
    let mut bound = register(&x, root, keys, events)?;
    // SAFETY: this task exclusively owns the connection, and the borrowed
    // socket stays open until the registration has been dropped.
    let fd = unsafe { tokio::io::unix::AsyncFd::register(x.stream().as_fd()) }
        .map_err(std::io::Error::from)?;
    let mut released = None;
    loop {
        while let Some(event) = x.poll_for_event()? {
            match event {
                XEvent::MappingNotify(e) if e.request != Mapping::POINTER => {
                    // This connection owns only the recorder's passive grabs.
                    x.ungrab_key(0, root, ModMask::ANY)?.check()?;
                    bound = register(&x, root, keys, events)?;
                    released = None;
                }
                XEvent::KeyRelease(e) => released = Some((e.detail, e.time)),
                XEvent::KeyPress(e) if released != Some((e.detail, e.time)) => {
                    let mods = u16::from(e.state) & 0xff;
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

    fn keyboard(codes: &[u8]) -> Keyboard {
        let mut symbols = [0; 256];
        symbols[21] = key::F8;
        symbols[32] = key::Alt_L;
        symbols[33] = key::Alt_R;
        symbols[34] = key::Super_L;
        symbols[35] = key::Caps_Lock;
        symbols[36] = key::Num_Lock;
        symbols[37] = key::Scroll_Lock;
        Keyboard::new(
            symbols,
            &GetModifierMappingReply {
                keycodes: codes.into(),
                ..Default::default()
            },
        )
    }

    #[test]
    fn remapped_locks_do_not_swallow_active_modifiers() {
        // Alt occupies Mod2, where many keyboards put Num Lock.
        let map = keyboard(&[0, 35, 0, 34, 32, 36, 0, 37]);
        let binding = chord("Alt+Super+F8").unwrap().unwrap();
        assert_eq!(
            map.resolve(binding),
            Some((21, u16::from(ModMask::M1 | ModMask::M2)))
        );
        let variants = map.lock_variants().collect::<Vec<_>>();
        assert_eq!(variants.len(), 8);
        assert!(variants.contains(&u16::from(ModMask::LOCK | ModMask::M3 | ModMask::M5)));
        assert!(variants.iter().all(|m| m & u16::from(ModMask::M2) == 0));
    }

    #[test]
    fn unavailable_or_ambiguous_modifiers_never_become_plain_function_keys() {
        let alt = chord("Alt+F8").unwrap().unwrap();
        for map in [keyboard(&[]), keyboard(&[0, 0, 0, 32, 33, 0, 0, 0])] {
            assert!(map.resolve(alt).is_none());
            assert_eq!(map.resolve(chord("F8").unwrap().unwrap()), Some((21, 0)));
        }
    }
}
