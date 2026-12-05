use anyhow::{Context, Result, ensure};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    ptr,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, EVENT_OBJECT_DESTROY, WINEVENT_OUTOFCONTEXT,
            WS_EX_NOACTIVATE,
        },
    },
};

use super::target::{STALE, WindowId};

struct State {
    next_cookie: u32,
    listed: HashMap<u32, WindowId>,
    fence: Option<(usize, mpsc::SyncSender<()>)>,
    watching: bool,
}

#[derive(Clone)]
pub(crate) struct WindowOffers(Arc<Mutex<State>>);
thread_local! { static OBSERVER: RefCell<Option<WindowOffers>> = const { RefCell::new(None) }; }

pub(crate) struct Hook(HWINEVENTHOOK);
impl Drop for Hook {
    fn drop(&mut self) {
        unsafe { UnhookWinEvent(self.0) };
        if let Some(watch) = OBSERVER.take() {
            let mut state = watch.0.lock().unwrap();
            state.watching = false;
            state.listed.clear();
            state.fence.take();
        }
    }
}

unsafe extern "system" fn destroyed(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != 0 || child != 0 {
        return;
    }
    OBSERVER.with_borrow(|watch| {
        if let Some(watch) = watch {
            let mut state = watch.0.lock().unwrap();
            state.listed.remove(&(hwnd as usize as u32));
            if state
                .fence
                .as_ref()
                .is_some_and(|(window, _)| *window == hwnd as usize)
                && let Some((_, done)) = state.fence.take()
            {
                let _ = done.try_send(());
            }
        }
    });
}

impl WindowOffers {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            next_cookie: RandomState::new().hash_one(std::process::id()) as u32,
            listed: HashMap::new(),
            fence: None,
            watching: false,
        })))
    }

    pub fn watch_on_message_thread(&self) -> Option<Hook> {
        let handle = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_DESTROY,
                EVENT_OBJECT_DESTROY,
                ptr::null_mut(),
                Some(destroyed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if handle.is_null() {
            return None;
        }
        OBSERVER.replace(Some(self.clone()));
        self.0.lock().unwrap().watching = true;
        Some(Hook(handle))
    }

    pub fn fresh(&self, hwnd: u32) -> WindowId {
        self.0.lock().unwrap().fresh(hwnd)
    }

    pub fn offer(&self, hwnd: u32) -> Option<WindowId> {
        let mut state = self.0.lock().unwrap();
        if !state.watching {
            return None;
        }
        if let Some(id) = state.listed.get(&hwnd) {
            return Some(*id);
        }
        let id = state.fresh(hwnd);
        state.listed.insert(hwnd, id);
        Some(id)
    }

    pub fn check(&self, id: WindowId) -> Result<()> {
        ensure!(
            self.0.lock().unwrap().listed.get(&id.hwnd()) == Some(&id),
            "{STALE}"
        );
        Ok(())
    }

    pub fn confirm(&self, id: WindowId) -> Result<()> {
        // Out-of-context WinEvents arrive in order. Our own destruction fences any earlier
        // destruction of the offered HWND, including one racing SetProp on this thread.
        let sentinel = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                windows_sys::w!("STATIC"),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        ensure!(!sentinel.is_null(), "Could not verify the selected window");
        let (done, received) = mpsc::sync_channel(1);
        self.0.lock().unwrap().fence = Some((sentinel as usize, done));
        let closed = unsafe { DestroyWindow(sentinel) };
        let observed = received.recv_timeout(Duration::from_secs(2));
        let mut state = self.0.lock().unwrap();
        state.fence.take();
        ensure!(closed != 0, "Could not verify the selected window");
        observed.context("Windows could not confirm the selected window's lifetime")?;
        ensure!(state.listed.get(&id.hwnd()) == Some(&id), "{STALE}");
        Ok(())
    }

    pub fn forget(&self, hwnd: u32) {
        self.0.lock().unwrap().listed.remove(&hwnd);
    }
}

impl State {
    fn fresh(&mut self, hwnd: u32) -> WindowId {
        self.next_cookie = self.next_cookie.wrapping_add(1).max(1);
        WindowId((u64::from(self.next_cookie) << 32) | u64::from(hwnd))
    }
}
