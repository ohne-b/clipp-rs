use super::offers::WindowOffers;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::PathBuf,
    sync::{Arc, OnceLock},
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowId(pub u64);
impl WindowId {
    pub(super) fn hwnd(self) -> u32 {
        self.0 as u32
    }
    fn cookie(self) -> usize {
        (self.0 >> 32) as usize
    }
    pub(super) fn check(self) -> Result<()> {
        let value = unsafe { GetPropA(self.hwnd() as HWND, property()?.as_ptr()) };
        ensure!(
            self.cookie() != 0 && value as usize == self.cookie(),
            "{STALE}"
        );
        Ok(())
    }
}

pub(crate) struct Binding {
    pub(super) id: WindowId,
}
impl Drop for Binding {
    fn drop(&mut self) {
        if self.id.check().is_ok()
            && let Ok(key) = property()
        {
            unsafe { RemovePropA(self.id.hwnd() as HWND, key.as_ptr()) };
        }
    }
}

impl Binding {
    pub fn normalize(&self, target: &mut String) {
        let raw = target
            .strip_prefix("window:")
            .and_then(|value| value.parse::<u32>().ok());
        if raw == Some(self.id.hwnd()) {
            *target = format!("window:{}", self.id.0);
        }
    }

    pub fn committed(&self, offers: &WindowOffers) {
        offers.forget(self.id.hwnd());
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
            && requested == previous.id.0
        {
            // Idle edits and turning replay off keep even a stale selection. Capture checks it on use.
            return Ok(Some(Arc::clone(previous)));
        }
        let raw = u32::try_from(requested).ok();
        let id = if let Some(hwnd) = raw {
            offers.fresh(hwnd)
        } else {
            let id = WindowId(requested);
            offers.check(id)?;
            if let Some(previous) = previous
                && previous.id.hwnd() == id.hwnd()
                && previous.id.check().is_ok()
            {
                offers.confirm(id)?;
                previous.id.check()?;
                *target = format!("window:{}", previous.id.0);
                return Ok(Some(Arc::clone(previous)));
            }
            id
        };
        let ok = unsafe { SetPropA(id.hwnd() as HWND, property()?.as_ptr(), id.cookie() as _) };
        ensure!(
            ok != 0,
            "Cannot bind the selected window. It may have closed or have higher privileges"
        );
        let binding = Arc::new(Self { id });
        if raw.is_none() {
            offers.confirm(id)?;
        }
        id.check()?;
        *target = format!("window:{}", id.0);
        Ok(Some(binding))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) enum Selector {
    Display(usize),
    Window(WindowId),
}

impl Selector {
    pub(super) fn resolve(target: &str) -> Result<Self> {
        if let Some(window) = target.strip_prefix("window:") {
            let id = WindowId(window.parse()?);
            id.check()?;
            return Ok(Self::Window(id));
        }
        super::windows::display(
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
            Self::Window(id) => write!(f, "hwnd={}", id.hwnd()),
        }
    }
}
