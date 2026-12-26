use super::{Chord, Keys, Trigger, bindings};
mod menu;

use crate::runtime::Event;
use anyhow::{Result, bail, ensure};
use std::{
    cell::Cell,
    os::windows::process::CommandExt,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        mpsc::{self, SyncSender},
    },
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const TRAY: u32 = WM_APP + 10;
const BIND: u32 = WM_APP + 11;
const FINISHED: u32 = WM_APP + 12;
const NOTICE: u32 = WM_APP + 13;
const SHOW_MENU: u32 = WM_APP + 14;
const RESTORE_ICON: u32 = WM_APP + 15;
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
thread_local! {
    static MENU_PENDING: Cell<bool> = const { Cell::new(false) };
}

unsafe extern "system" fn tray_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == TRAY {
            match lparam as u32 & 0xffff {
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    // A single click can deliver both events, including during TrackPopupMenu.
                    if !MENU_PENDING.replace(true) && PostMessageW(hwnd, SHOW_MENU, 0, 0) == 0 {
                        MENU_PENDING.set(false);
                    }
                }
                NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONUP => {
                    PostMessageW(hwnd, WM_COMMAND, 1, 0);
                }
                _ => {}
            }
            return 0;
        }
        if message >= 0xc000 && message == GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32 {
            PostMessageW(hwnd, RESTORE_ICON, 0, 0);
            return 0;
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn native(chord: Chord) -> (u32, u32) {
    let mut mods = MOD_NOREPEAT;
    for (enabled, mask) in [
        (chord.control, MOD_CONTROL),
        (chord.alt, MOD_ALT),
        (chord.shift, MOD_SHIFT),
        (chord.super_key, MOD_WIN),
    ] {
        if enabled {
            mods |= mask;
        }
    }
    let key = match chord.trigger {
        Trigger::Key(key) => u32::from(key),
        Trigger::Function(n) => 0x6f + u32::from(n),
    };
    (mods, key)
}
fn register(hwnd: HWND, keys: Keys) -> Result<()> {
    for (i, key) in keys.into_iter().enumerate() {
        if let Some((mods, k)) = key.map(native)
            && unsafe { RegisterHotKey(hwnd, i as i32 + 1, mods, k) } == 0
        {
            for j in 0..i {
                unsafe {
                    UnregisterHotKey(hwnd, j as i32 + 1);
                }
            }
            let action = [
                "replay",
                "session",
                "bookmark",
                "shared replay and bookmark",
                "screenshot",
                "alternate replay",
            ][i];
            bail!("The {action} shortcut is already in use")
        }
    }
    Ok(())
}
pub struct Tray {
    pub(crate) windows: crate::capture::WindowOffers,
    menu_state: Arc<Mutex<menu::State>>,
    hwnd: isize,
    thread: std::thread::JoinHandle<()>,
    binding: SyncSender<(Keys, SyncSender<Result<(), String>>)>,
    notices: SyncSender<String>,
}
impl Tray {
    pub fn set_capture_state(&self, active: bool, recording: bool) {
        *self.menu_state.lock().unwrap() = menu::State { active, recording };
    }
    pub fn bind(&self, settings: &clipp_protocol::Settings) -> Result<()> {
        let keys = bindings(settings)?;
        let (tx, rx) = mpsc::sync_channel(1);
        self.binding.try_send((keys, tx))?;
        ensure!(
            unsafe { PostMessageW(self.hwnd as HWND, BIND, 0, 0) } != 0,
            "Tray is unavailable"
        );
        rx.recv_timeout(std::time::Duration::from_secs(3))?
            .map_err(anyhow::Error::msg)
    }
    pub fn notify(&self, s: &str) {
        if self.notices.try_send(s.to_owned()).is_ok() {
            unsafe {
                PostMessageW(self.hwnd as HWND, NOTICE, 0, 0);
            }
        }
    }
    pub fn close(self) {
        unsafe {
            SendNotifyMessageW(self.hwnd as HWND, WM_CANCELMODE, 0, 0);
            PostMessageW(self.hwnd as HWND, FINISHED, 0, 0);
        }
        let _ = self.thread.join();
    }
}
fn close_dashboard() {
    unsafe extern "system" fn close(hwnd: HWND, marker: LPARAM) -> i32 {
        if !unsafe { GetPropW(hwnd, marker as *const u16) }.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        1
    }
    if let Ok(scope) = clipp_protocol::scope() {
        let marker = wide(&format!("ClippRS.Dashboard.{scope}"));
        unsafe {
            EnumWindows(Some(close), marker.as_ptr() as LPARAM);
        }
    }
}
fn open_dashboard() -> Result<()> {
    let exe = std::env::current_exe()?.with_file_name("clipp-dashboard.exe");
    std::process::Command::new(exe)
        .creation_flags(0x08000000)
        .spawn()?;
    Ok(())
}
pub fn spawn(events: SyncSender<Event>) -> Result<Tray> {
    let windows = crate::capture::WindowOffers::new();
    let observed = windows.clone();
    let menu_state = Arc::new(Mutex::new(menu::State::default()));
    let current = menu_state.clone();
    let (ready, rx) = mpsc::sync_channel(1);
    let (binding, bindings) = mpsc::sync_channel::<(Keys, SyncSender<Result<(), String>>)>(1);
    let (notices, notice_rx) = mpsc::sync_channel::<String>(2);
    let thread = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let name = wide(&format!(
                "ClippRS.Tray.{}",
                clipp_protocol::scope().unwrap_or_default()
            ));
            let inst = GetModuleHandleW(null());
            let class = WNDCLASSW {
                lpfnWndProc: Some(tray_window_proc),
                hInstance: inst,
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            RegisterClassW(&class);
            let hwnd = CreateWindowExW(
                0,
                name.as_ptr(),
                wide("clipp-rs Engine").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                inst,
                null(),
            );
            if hwnd.is_null() {
                let _ = ready.send(Err(std::io::Error::last_os_error().to_string()));
                return;
            }
            let explorer = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, explorer as isize);
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP,
                uCallbackMessage: TRAY,
                ..Default::default()
            };
            data.hIcon = LoadIconW(inst, 101usize as *const u16);
            let tip = wide("clipp-rs • Local recorder");
            data.szTip[..tip.len()].copy_from_slice(&tip);
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                let _ = ready.send(Err("Windows could not create the notification icon".into()));
                return;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
            let _watch = observed.watch_on_message_thread(hwnd);
            let _ = ready.send(Ok(hwnd as isize));
            let mut keys = Keys::default();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                let action = match msg.message {
                    FINISHED => {
                        close_dashboard();
                        break;
                    }
                    BIND => {
                        if let Ok((new, reply)) = bindings.try_recv() {
                            let result = if new == keys {
                                Ok(())
                            } else {
                                for i in 1..=keys.len() as i32 {
                                    UnregisterHotKey(hwnd, i);
                                }
                                match register(hwnd, new) {
                                    Ok(()) => {
                                        keys = new;
                                        Ok(())
                                    }
                                    Err(e) => {
                                        let restored = register(hwnd, keys);
                                        if restored.is_err() {
                                            keys = Keys::default()
                                        }
                                        Err(format!(
                                            "{e}{}",
                                            if restored.is_err() {
                                                "; previous shortcuts could not be restored"
                                            } else {
                                                ""
                                            }
                                        ))
                                    }
                                }
                            };
                            let _ = reply.send(result);
                        }
                        0
                    }
                    NOTICE => {
                        if let Ok(s) = notice_rx.try_recv() {
                            data.uFlags = NIF_INFO;
                            // Saved recordings have their own opt-in sound when the export completes.
                            data.dwInfoFlags = if s.starts_with("Saved ") && s.ends_with(".mp4") {
                                NIIF_NOSOUND
                            } else {
                                0
                            };
                            data.szInfo.fill(0);
                            for (dst, src) in data.szInfo.iter_mut().take(254).zip(s.encode_utf16())
                            {
                                *dst = src;
                            }
                            let title = wide("clipp-rs");
                            data.szInfoTitle[..title.len()].copy_from_slice(&title);
                            Shell_NotifyIconW(NIM_MODIFY, &data);
                            data.uFlags = NIF_ICON | NIF_TIP | NIF_MESSAGE | NIF_SHOWTIP;
                        }
                        0
                    }
                    WM_HOTKEY => match msg.wParam {
                        1 => 2,
                        2 => 3,
                        3 => 5,
                        4 => 6,
                        5 => 7,
                        6 => 8,
                        _ => 0,
                    },
                    WM_COMMAND => msg.wParam as u32 & 0xffff,
                    SHOW_MENU => {
                        let state = *current.lock().unwrap();
                        let action = menu::show(hwnd, state);
                        MENU_PENDING.set(false);
                        action
                    }
                    RESTORE_ICON => {
                        Shell_NotifyIconW(NIM_ADD, &data);
                        Shell_NotifyIconW(NIM_SETVERSION, &data);
                        0
                    }
                    _ => {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                        0
                    }
                };
                match action {
                    8 => {
                        let _ = events.try_send(Event::AlternateReplay);
                    }
                    1 => {
                        if let Err(e) = open_dashboard() {
                            let _ = events.try_send(Event::Notice(e.to_string()));
                        }
                    }
                    2 => {
                        let _ = events.try_send(Event::Save);
                    }
                    3 => {
                        let _ = events.try_send(Event::Toggle);
                    }
                    5 => {
                        let _ = events.try_send(Event::Bookmark);
                    }
                    6 => {
                        let _ = events.try_send(Event::SaveAndBookmark);
                    }
                    7 => {
                        let _ = events.try_send(Event::Screenshot);
                    }
                    4 => {
                        let _ = events.try_send(Event::Quit);
                    }
                    _ => {}
                }
            }
            Shell_NotifyIconW(NIM_DELETE, &data);
            DestroyWindow(hwnd);
        })?;
    let hwnd = rx.recv()?.map_err(anyhow::Error::msg)?;
    Ok(Tray {
        windows,
        menu_state,
        hwnd,
        thread,
        binding,
        notices,
    })
}

#[test]
fn function_key_maps_to_win32_registration() {
    assert_eq!(
        native(super::chord("Ctrl+Alt+F8").unwrap().unwrap()),
        (MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 119)
    )
}

pub(crate) fn recording_sound() {
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK,
        );
    }
}
