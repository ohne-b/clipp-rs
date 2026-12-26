use crate::{Dashboard, Store};
use anyhow::Result;
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Input::{
            GetRegisteredRawInputDevices, KeyboardAndMouse::*, RAWINPUTDEVICE, RIDEV_NOHOTKEYS,
            RIDEV_REMOVE, RegisterRawInputDevices,
        },
        WindowsAndMessaging::*,
    },
};

const DEVICE_SIZE: u32 = size_of::<RAWINPUTDEVICE>() as u32;

// Suppress registered application hotkeys only while the dashboard has keyboard focus.
// Preserve the backend's previous raw keyboard registration and its target window.
fn suppress_hotkeys() -> Result<RAWINPUTDEVICE> {
    let keyboard = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: RIDEV_NOHOTKEYS,
        hwndTarget: HWND::default(),
    };
    let mut count = 0;
    unsafe {
        if GetRegisteredRawInputDevices(None, &mut count, DEVICE_SIZE) == u32::MAX {
            return Err(windows::core::Error::from_thread().into());
        }
        let mut devices = vec![RAWINPUTDEVICE::default(); count as usize];
        if count > 0
            && GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut count, DEVICE_SIZE)
                == u32::MAX
        {
            return Err(windows::core::Error::from_thread().into());
        }
        let previous = devices
            .into_iter()
            .find(|d| d.usUsagePage == 1 && d.usUsage == 6)
            .unwrap_or(RAWINPUTDEVICE {
                dwFlags: RIDEV_REMOVE,
                ..keyboard
            });
        RegisterRawInputDevices(&[keyboard], DEVICE_SIZE)?;
        Ok(previous)
    }
}

#[derive(Default)]
pub(super) struct Recorder {
    previous: Cell<Option<RAWINPUTDEVICE>>,
    pressed: Cell<Option<(VIRTUAL_KEY, [bool; 4])>>,
}

impl Recorder {
    pub(super) fn attach(self: &Rc<Self>, ui: &Dashboard) {
        let weak = ui.as_weak();
        let recorder = self.clone();
        ui.global::<Store>().on_record_shortcut(move |row| {
            let Some(ui) = weak.upgrade() else { return };
            recorder.cancel(&ui);
            if (0..5).contains(&row)
                && ui.get_connected()
                && !ui.get_shortcuts_pending()
                && recorder.previous.get().is_none()
            {
                match suppress_hotkeys() {
                    Ok(prior) => {
                        recorder.previous.set(Some(prior));
                        ui.set_capture_row(row);
                    }
                    Err(error) => {
                        ui.set_message(format!("Could not record a shortcut. {error}").into())
                    }
                }
            }
        });
    }

    fn cancel(&self, ui: &Dashboard) {
        ui.set_capture_row(-1);
        self.pressed.set(None);
        if let Some(prior) = self.previous.take()
            && let Err(error) = unsafe { RegisterRawInputDevices(&[prior], DEVICE_SIZE) }
        {
            self.previous.set(Some(prior));
            ui.set_message(format!("Could not restore keyboard input. {error}").into());
        }
    }

    pub(super) fn handle(
        &self,
        weak: &slint::Weak<Dashboard>,
        message: u32,
        wp: WPARAM,
        lp: LPARAM,
    ) -> bool {
        if self.previous.get().is_none() {
            return false;
        }
        let Some(ui) = weak.upgrade() else {
            return false;
        };
        if ui.get_capture_row() < 0 {
            return false;
        }
        let key = VIRTUAL_KEY(wp.0 as u16);
        match message {
            WM_KILLFOCUS => {
                self.cancel(&ui);
                false
            }
            WM_KEYDOWN | WM_SYSKEYDOWN if key == VK_TAB => {
                self.cancel(&ui);
                false
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if key == VK_ESCAPE {
                    self.cancel(&ui);
                } else if lp.0 & (1 << 30) == 0
                    && self.pressed.get().is_none()
                    && !matches!(key, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN)
                {
                    let down = |v: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(v.0)) < 0 };
                    self.pressed.set(Some((
                        key,
                        [
                            down(VK_CONTROL),
                            down(VK_MENU),
                            down(VK_SHIFT),
                            down(VK_LWIN) || down(VK_RWIN),
                        ],
                    )));
                }
                true
            }
            WM_KEYUP | WM_SYSKEYUP => {
                if let Some((trigger, modifiers)) = self.pressed.get()
                    && key == trigger
                {
                    self.pressed.set(None);
                    if let Some(chord) = chord(trigger, modifiers) {
                        let mut draft = ui.get_shortcut_draft();
                        match ui.get_capture_row() {
                            0 => draft.replay = chord.into(),
                            1 => draft.session = chord.into(),
                            2 => draft.bookmark = chord.into(),
                            3 => draft.screenshot = chord.into(),
                            4 => draft.alternate = chord.into(),
                            _ => return false,
                        }
                        self.cancel(&ui);
                        ui.set_shortcut_draft(draft);
                        ui.global::<crate::Store>().invoke_save_shortcuts();
                    } else {
                        ui.set_message(
                            "Use a letter, digit or F1–F24 (except F12), or press Esc to cancel."
                                .into(),
                        );
                    }
                }
                true
            }
            WM_CHAR | WM_SYSCHAR | WM_DEADCHAR | WM_SYSDEADCHAR => true,
            _ => false,
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(prior) = self.previous.take() {
            let _ = unsafe { RegisterRawInputDevices(&[prior], DEVICE_SIZE) };
        }
    }
}

fn chord(key: VIRTUAL_KEY, modifiers: [bool; 4]) -> Option<String> {
    let trigger = if (VK_A.0..=VK_Z.0).contains(&key.0) || (VK_0.0..=VK_9.0).contains(&key.0) {
        char::from(key.0 as u8).to_string()
    } else if (VK_F1.0..=VK_F24.0).contains(&key.0) && key != VK_F12 {
        format!("F{}", key.0 - VK_F1.0 + 1)
    } else {
        return None;
    };
    let mut parts: Vec<_> = ["Ctrl", "Alt", "Shift", "Win"]
        .into_iter()
        .zip(modifiers)
        .filter_map(|(name, down)| down.then_some(name))
        .collect();
    parts.push(&trigger);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_only_triggers_the_engine_can_register() {
        assert_eq!(
            chord(VK_F24, [true; 4]).as_deref(),
            Some("Ctrl+Alt+Shift+Win+F24")
        );
        assert_eq!(
            chord(VK_F8, [true, true, false, false]).as_deref(),
            Some("Ctrl+Alt+F8")
        );
        assert_eq!(chord(VK_Z, [false; 4]).as_deref(), Some("Z"));
        assert_eq!(chord(VK_0, [false; 4]).as_deref(), Some("0"));
        for key in [VK_ESCAPE, VK_F12, VK_SHIFT, VK_SPACE] {
            assert!(chord(key, [false; 4]).is_none());
        }
    }
}
