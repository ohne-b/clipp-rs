use super::offers::WindowOffers;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    hash::{BuildHasher, RandomState},
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, OnceLock, Weak,
        atomic::{AtomicUsize, Ordering},
    },
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{GetPropA, RemovePropA, SetPropA},
};

pub(super) const STALE: &str = "The selected window has closed or changed. Select the window again";

fn property() -> Result<&'static str> {
    static KEY: OnceLock<String> = OnceLock::new();
    if let Some(key) = KEY.get() {
        return Ok(key);
    }
    let key = format!(
        "ClippRS.Capture.{}.{}\0",
        clipp_protocol::current_user_sid()?,
        clipp_protocol::scope()?
    );
    Ok(KEY.get_or_init(|| key))
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowId(pub u64);
impl WindowId {
    pub(super) fn hwnd(self) -> u32 {
        self.0 as u32
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowMark {
    pub(super) id: WindowId,
    cookie: usize,
}
impl WindowMark {
    pub(super) fn check(self) -> Result<()> {
        let value = unsafe { GetPropA(self.id.hwnd() as HWND, property()?.as_ptr()) };
        ensure!(self.cookie != 0 && value as usize == self.cookie, "{STALE}");
        Ok(())
    }
}

pub(crate) struct Binding {
    pub(super) mark: WindowMark,
    pub(crate) executable: Option<PathBuf>,
}
// Only the selected window, an accepted screenshot and an in-progress settings change own bindings.
static BINDINGS: Mutex<Vec<(WindowMark, Weak<Binding>)>> = Mutex::new(Vec::new());

impl Drop for Binding {
    fn drop(&mut self) {
        let mut bindings = BINDINGS.lock().unwrap();
        if let Some(i) = bindings
            .iter()
            .position(|(_, weak)| std::ptr::eq(weak.as_ptr(), self))
        {
            bindings.swap_remove(i);
            if self.mark.check().is_ok()
                && let Ok(key) = property()
            {
                unsafe { RemovePropA(self.mark.id.hwnd() as HWND, key.as_ptr()) };
            }
        }
    }
}

impl Binding {
    pub(crate) fn alive(&self) -> bool {
        self.mark.check().is_ok()
    }

    pub fn normalize(&self, target: &mut String) {
        let raw = target
            .strip_prefix("window:")
            .and_then(|value| value.parse::<u32>().ok());
        if raw == Some(self.mark.id.hwnd()) {
            *target = format!("window:{}", self.mark.id.0);
        }
    }

    pub(super) fn live_mark(hwnd: u32) -> Option<WindowMark> {
        BINDINGS
            .lock()
            .unwrap()
            .iter()
            .map(|(mark, _)| *mark)
            .find(|mark| mark.id.hwnd() == hwnd && mark.check().is_ok())
    }

    fn acquire(id: WindowId) -> Result<Arc<Self>> {
        let mut bindings = BINDINGS.lock().unwrap();
        if let Some(binding) = bindings
            .iter()
            .find(|(live, _)| live.id.hwnd() == id.hwnd() && live.check().is_ok())
            .and_then(|(_, weak)| weak.upgrade())
        {
            return Ok(binding);
        }
        // Reopening the same picker choice must never revive an older worker's native marker.
        static NEXT: LazyLock<AtomicUsize> = LazyLock::new(|| {
            AtomicUsize::new(
                ((RandomState::new().hash_one(std::process::id()) as usize) >> 1).max(1),
            )
        });
        let cookie = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .map_err(|_| anyhow::anyhow!("Restart the recorder to select a new window"))?;
        let mark = WindowMark { id, cookie };
        let ok = unsafe { SetPropA(id.hwnd() as HWND, property()?.as_ptr(), cookie as _) };
        ensure!(
            ok != 0,
            "Cannot bind the selected window. It may have closed or have higher privileges"
        );
        let binding = Arc::new(Self {
            mark,
            executable: Selector::Window(mark).executable(),
        });
        bindings.retain(|(other, _)| other.id.hwnd() != id.hwnd());
        bindings.push((mark, Arc::downgrade(&binding)));
        Ok(binding)
    }

    pub fn prepare(
        target: &mut String,
        previous: Option<&Arc<Self>>,
        offers: &WindowOffers,
    ) -> Result<Option<Arc<Self>>> {
        let Some(window) = target.strip_prefix("window:") else {
            return Ok(None);
        };
        let requested: u64 = window.parse()?;
        if requested == 0 {
            return Ok(None);
        }
        if let Some(previous) = previous
            && requested == previous.mark.id.0
        {
            // Idle edits and turning replay off keep even a stale selection. Capture checks it on use.
            return Ok(Some(Arc::clone(previous)));
        }
        let (id, listed) = if let Ok(hwnd) = u32::try_from(requested) {
            offers.raw(hwnd)
        } else {
            let id = WindowId(requested);
            ensure!(offers.contains(id), "{STALE}");
            (id, true)
        };
        let binding = Self::acquire(id)?;
        if listed {
            offers.confirm(id)?;
        }
        binding.mark.check()?;
        *target = format!("window:{}", binding.mark.id.0);
        Ok(Some(binding))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum Selector {
    Display(usize),
    Window(WindowMark),
}

impl Selector {
    pub(in crate::capture) fn resolve(target: &str, selected: Option<&Binding>) -> Result<Self> {
        if target == clipp_protocol::AUTO_GAME {
            let binding = selected.filter(|w| w.alive()).context(
                "Waiting for a recognized game. Open a game or add it in Capture settings",
            )?;
            return Ok(Self::Window(binding.mark));
        }
        if let Some(window) = target.strip_prefix("window:") {
            let id = WindowId(window.parse()?);
            let mark = Binding::live_mark(id.hwnd())
                .filter(|mark| mark.id == id)
                .context(STALE)?;
            return Ok(Self::Window(mark));
        }
        super::sources::display(
            target
                .strip_prefix("display:")
                .context("Invalid target")?
                .parse()?,
        )
    }

    pub(crate) fn check(self) -> Result<()> {
        match self {
            Self::Window(id) => id.check(),
            Self::Display(handle) => {
                ensure!(handle != 0, "Invalid display");
                Ok(())
            }
        }
    }

    pub(crate) fn executable(self) -> Option<PathBuf> {
        self.check().ok()?;
        let exe = super::games::executable(&self.to_string())?;
        self.check().ok()?;
        Some(exe)
    }
}

impl fmt::Display for Selector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Display(handle) => write!(f, "hmonitor={handle}"),
            Self::Window(mark) => write!(f, "hwnd={}", mark.id.hwnd()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ptr, sync::Barrier, thread};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE,
    };

    #[test]
    fn finishing_a_screenshot_cannot_remove_a_reselected_window_marker() -> Result<()> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                windows_sys::w!("STATIC"),
                ptr::null(),
                0,
                0,
                0,
                8,
                8,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let id = WindowId((123u64 << 32) | hwnd as usize as u64);
        for _ in 0..32 {
            let finishing_shot = Binding::acquire(id)?;
            let go = Barrier::new(2);
            let selected = thread::scope(|scope| {
                scope.spawn(|| {
                    go.wait();
                    drop(finishing_shot);
                });
                go.wait();
                Binding::acquire(id)
            })?;
            let original = selected.mark;
            original.check()?;
            drop(selected);
            let reopened = Binding::acquire(id)?;
            assert_ne!(original.cookie, reopened.mark.cookie);
            assert!(original.check().is_err());
            reopened.mark.check()?;
        }
        assert_ne!(unsafe { DestroyWindow(hwnd) }, 0);
        Ok(())
    }
}
