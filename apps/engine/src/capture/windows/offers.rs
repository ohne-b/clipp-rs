use super::target::{STALE, WindowId, WindowMark};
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
    System::Threading::GetCurrentThreadId,
    UI::{
        Accessibility::{HWINEVENTHOOK, NotifyWinEvent, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::{EVENT_OBJECT_DESTROY, WINEVENT_OUTOFCONTEXT},
    },
};

// An application-defined object ID in the recorder's own hidden tray window.
const PICKER_REQUEST: i32 = 0x4352;
struct Fence {
    ticket: i32,
    done: mpsc::SyncSender<()>,
}
struct State {
    next_cookie: u32,
    listed: HashMap<u32, WindowId>,
    tray: usize,
    tray_thread: u32,
    ticket: i32,
    fence: Option<Fence>,
}
impl State {
    fn fresh(&mut self, hwnd: u32) -> WindowId {
        self.next_cookie = self.next_cookie.wrapping_add(1).max(1);
        WindowId((u64::from(self.next_cookie) << 32) | u64::from(hwnd))
    }
    fn destroyed(&mut self, hwnd: usize, object: i32, child: i32, thread: u32) {
        if object == 0 && child == 0 {
            self.listed.remove(&(hwnd as u32));
        } else if object == PICKER_REQUEST
            && hwnd == self.tray
            && thread == self.tray_thread
            && self.fence.as_ref().is_some_and(|f| f.ticket == child)
            && let Some(fence) = self.fence.take()
        {
            let _ = fence.done.try_send(());
        }
    }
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
            state.tray = 0;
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
    thread: u32,
    _: u32,
) {
    OBSERVER.with_borrow(|watch| {
        if let Some(watch) = watch {
            watch
                .0
                .lock()
                .unwrap()
                .destroyed(hwnd as usize, object, child, thread);
        }
    });
}

impl WindowOffers {
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new(State {
            next_cookie: RandomState::new().hash_one(std::process::id()) as u32,
            listed: HashMap::new(),
            tray: 0,
            tray_thread: 0,
            ticket: 0,
            fence: None,
        })))
    }

    pub fn watch_on_message_thread(&self, tray: HWND) -> Option<Hook> {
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
        let mut state = self.0.lock().unwrap();
        state.tray = tray as usize;
        state.tray_thread = unsafe { GetCurrentThreadId() };
        Some(Hook(handle))
    }

    pub fn raw(&self, hwnd: u32) -> (WindowId, bool) {
        let mut state = self.0.lock().unwrap();
        match state.listed.get(&hwnd).copied() {
            Some(offered) => (offered, true),
            None => (state.fresh(hwnd), false),
        }
    }

    pub fn watching(&self) -> bool {
        self.0.lock().unwrap().tray != 0
    }

    pub fn offer(&self, hwnd: u32, selected: Option<WindowMark>) -> WindowId {
        let mut state = self.0.lock().unwrap();
        if let Some(selected) = selected {
            if selected.check().is_ok() {
                state.listed.insert(hwnd, selected.id);
                return selected.id;
            }
            if state.listed.get(&hwnd) == Some(&selected.id) {
                state.listed.remove(&hwnd);
            }
        }
        if let Some(id) = state.listed.get(&hwnd) {
            return *id;
        }
        let id = state.fresh(hwnd);
        state.listed.insert(hwnd, id);
        id
    }

    pub fn contains(&self, id: WindowId) -> bool {
        self.0.lock().unwrap().listed.get(&id.hwnd()) == Some(&id)
    }

    pub fn confirm(&self, id: WindowId) -> Result<()> {
        self.sync()?;
        ensure!(self.contains(id), "{STALE}");
        Ok(())
    }

    pub fn sync(&self) -> Result<()> {
        // The same out-of-context hook receives destroys and this request's retirement in order.
        // A ticket on the recorder's own window distinguishes a late acknowledgement from a new request.
        let (done, received) = mpsc::sync_channel(1);
        let (tray, ticket) = {
            let mut state = self.0.lock().unwrap();
            ensure!(
                state.tray != 0 && state.fence.is_none(),
                "Window lifetime observer is unavailable"
            );
            state.ticket = state
                .ticket
                .checked_add(1)
                .context("Restart the recorder to refresh window sources")?;
            state.fence = Some(Fence {
                ticket: state.ticket,
                done,
            });
            (state.tray, state.ticket)
        };
        unsafe { NotifyWinEvent(EVENT_OBJECT_DESTROY, tray as HWND, PICKER_REQUEST, ticket) };
        let observed = received.recv_timeout(Duration::from_secs(2));
        if observed.is_err() {
            self.0.lock().unwrap().fence.take();
        }
        observed.context("Windows could not confirm the window list; refresh sources")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_current_ticket_on_the_tray_window_acknowledges_a_fence() {
        let offers = WindowOffers::new();
        let mut state = offers.0.lock().unwrap();
        let (done, received) = mpsc::sync_channel(1);
        state.tray = 17;
        state.tray_thread = 7;
        state.fence = Some(Fence { ticket: 42, done });
        for (hwnd, object, child, thread) in [
            (17, 0, 0, 7),
            (17, PICKER_REQUEST, 41, 7),
            (17, PICKER_REQUEST, 42, 8),
            (18, PICKER_REQUEST, 42, 7),
        ] {
            state.destroyed(hwnd, object, child, thread);
            assert!(received.try_recv().is_err());
        }
        state.destroyed(17, PICKER_REQUEST, 42, 7);
        received.try_recv().unwrap();
    }
}
