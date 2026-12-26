use super::wide;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        UI::{Accessibility::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

#[derive(Clone, Copy, Default)]
pub(super) struct State {
    pub active: bool,
    pub recording: bool,
}

// Windows 11 exposes native dark menus through optional uxtheme ordinals.
fn prepare_theme(hwnd: HWND) -> HMODULE {
    unsafe {
        let lib = LoadLibraryExW(w!("uxtheme.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return lib;
        }
        if let (Some(mode), Some(window), Some(flush)) = (
            GetProcAddress(lib, 135 as _),
            GetProcAddress(lib, 133 as _),
            GetProcAddress(lib, 136 as _),
        ) {
            let mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(mode);
            let window: unsafe extern "system" fn(HWND, bool) -> bool = std::mem::transmute(window);
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            let mut contrast = HIGHCONTRASTW {
                cbSize: size_of::<HIGHCONTRASTW>() as u32,
                ..Default::default()
            };
            let dark = SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                (&raw mut contrast).cast(),
                0,
            ) != 0
                && contrast.dwFlags & HCF_HIGHCONTRASTON == 0;
            mode(if dark { 2 } else { 0 });
            window(hwnd, dark);
            flush();
        }
        lib
    }
}

struct Popup(HMENU);

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}

impl Popup {
    fn new() -> std::io::Result<Self> {
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }

    fn append(&self, flags: u32, id: usize, label: &str) -> std::io::Result<()> {
        if unsafe { AppendMenuW(self.0, flags, id, wide(label).as_ptr()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn recorder(state: State) -> std::io::Result<Self> {
        let menu = Self::new()?;
        menu.append(MF_STRING, 1, "Open dashboard")?;
        menu.append(
            if state.recording {
                MF_CHECKED
            } else {
                MF_STRING
            },
            3,
            "Record session",
        )?;
        let capture = Self::new()?;
        capture.append(
            if state.active { MF_STRING } else { MF_GRAYED },
            2,
            "Save replay",
        )?;
        capture.append(
            if state.recording {
                MF_STRING
            } else {
                MF_GRAYED
            },
            5,
            "Bookmark session",
        )?;
        capture.append(MF_STRING, 7, "Take screenshot")?;
        menu.append(MF_POPUP, capture.0 as usize, "Capture")?;
        std::mem::forget(capture); // DestroyMenu on the parent also destroys its submenus.
        menu.append(MF_SEPARATOR, 0, "")?;
        menu.append(MF_STRING, 4, "Quit")?;
        Ok(menu)
    }
}

pub(super) fn show(hwnd: HWND, state: State) -> u32 {
    let Ok(menu) = Popup::recorder(state) else {
        return 0;
    };
    unsafe {
        let mut pos = POINT::default();
        let has_cursor = GetCursorPos(&mut pos) != 0;
        let icon = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: hwnd,
            uID: 1,
            ..Default::default()
        };
        let mut rect = RECT::default();
        if Shell_NotifyIconGetRect(&icon, &mut rect) == 0
            && (!has_cursor
                || pos.x < rect.left
                || pos.x >= rect.right
                || pos.y < rect.top
                || pos.y >= rect.bottom)
        {
            pos = POINT {
                x: (rect.left + rect.right) / 2,
                y: (rect.top + rect.bottom) / 2,
            };
        }
        SetWindowPos(
            hwnd,
            null_mut(),
            pos.x,
            pos.y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
        );
        let theme = prepare_theme(hwnd);
        SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        if !theme.is_null() {
            FreeLibrary(theme);
        }
        command as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_menu_reflects_recorder_state() {
        for (active, recording) in [(false, false), (true, false), (true, true)] {
            let menu = Popup::recorder(State { active, recording }).unwrap();
            unsafe {
                assert_eq!(GetMenuItemCount(menu.0), 5);
                assert_eq!(GetMenuItemID(menu.0, 0), 1);
                assert_eq!(
                    GetMenuState(menu.0, 3, MF_BYCOMMAND) & MF_CHECKED != 0,
                    recording
                );
                let capture = GetSubMenu(menu.0, 2);
                assert_eq!(GetMenuItemCount(capture), 3);
                assert_eq!(
                    GetMenuState(capture, 2, MF_BYCOMMAND) & MF_GRAYED == 0,
                    active
                );
                assert_eq!(
                    GetMenuState(capture, 5, MF_BYCOMMAND) & MF_GRAYED == 0,
                    recording
                );
                assert_eq!(GetMenuItemID(capture, 2), 7);
                assert_ne!(GetMenuState(menu.0, 3, MF_BYPOSITION) & MF_SEPARATOR, 0);
                assert_eq!(GetMenuItemID(menu.0, 4), 4);
            }
        }
    }
}
