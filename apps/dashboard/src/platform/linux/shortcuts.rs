use crate::{Dashboard, Store};
use slint::{
    ComponentHandle,
    winit_030::winit::{
        event::WindowEvent,
        keyboard::{Key, ModifiersState, NamedKey},
    },
};

pub(super) fn attach(ui: &Dashboard) {
    let weak = ui.as_weak();
    ui.global::<Store>().on_record_shortcut(move |row| {
        if let Some(ui) = weak.upgrade() {
            let active = (0..5).contains(&row) && ui.get_connected() && !ui.get_shortcuts_pending();
            ui.set_capture_row(if active { row } else { -1 });
        }
    });
}

fn chord(key: &Key, modifiers: ModifiersState) -> Option<String> {
    let trigger = match key {
        Key::Character(s) if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
            s.to_ascii_uppercase()
        }
        Key::Named(key) => {
            let name = format!("{key:?}");
            let n = name.strip_prefix('F')?.parse::<u8>().ok()?;
            if !(1..=24).contains(&n) || n == 12 {
                return None;
            }
            name
        }
        _ => return None,
    };
    let mut keys = Vec::new();
    if modifiers.control_key() {
        keys.push("Ctrl")
    }
    if modifiers.alt_key() {
        keys.push("Alt")
    }
    if modifiers.shift_key() {
        keys.push("Shift")
    }
    if modifiers.super_key() {
        keys.push("Super")
    }
    keys.push(&trigger);
    Some(keys.join("+"))
}

pub(super) fn handle(ui: &Dashboard, event: &WindowEvent, modifiers: &mut ModifiersState) -> bool {
    match event {
        WindowEvent::ModifiersChanged(state) => *modifiers = state.state(),
        WindowEvent::Focused(false) => {
            *modifiers = ModifiersState::empty();
            ui.set_capture_row(-1);
        }
        WindowEvent::KeyboardInput { event, .. } if ui.get_capture_row() >= 0 => {
            if !event.state.is_pressed() || event.repeat {
                return true;
            }
            match &event.logical_key {
                Key::Named(NamedKey::Escape | NamedKey::Tab) => {
                    ui.set_capture_row(-1);
                    return event.logical_key != Key::Named(NamedKey::Tab);
                }
                Key::Named(
                    NamedKey::Control | NamedKey::Shift | NamedKey::Super | NamedKey::Alt,
                ) => return true,
                _ => {}
            }
            let Some(chord) = chord(&event.logical_key, *modifiers) else {
                ui.set_message("Use a letter, digit or F1–F24 except F12. Escape cancels.".into());
                return true;
            };
            let mut draft = ui.get_shortcut_draft();
            match ui.get_capture_row() {
                0 => draft.replay = chord.into(),
                1 => draft.session = chord.into(),
                2 => draft.bookmark = chord.into(),
                3 => draft.screenshot = chord.into(),
                4 => draft.alternate = chord.into(),
                _ => return false,
            }
            ui.set_capture_row(-1);
            ui.set_shortcut_draft(draft);
            ui.global::<Store>().invoke_save_shortcuts();
            return true;
        }
        _ => {}
    }
    false
}
