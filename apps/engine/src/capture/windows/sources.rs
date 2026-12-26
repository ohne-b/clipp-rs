use super::target::WindowId;
use super::{Binding, Selector, WindowOffers};
use anyhow::{Context, Result};
use clipp_protocol::Choice;
use std::{mem::size_of, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
    Storage::FileSystem::GetDiskFreeSpaceExW,
    UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, IsWindowVisible, MONITORINFOF_PRIMARY},
};

struct Monitor {
    handle: usize,
    rect: RECT,
    primary: bool,
}

unsafe extern "system" fn monitor_cb(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(handle, &mut info) } != 0 {
        unsafe { &mut *(data as *mut Vec<Monitor>) }.push(Monitor {
            handle: handle as usize,
            rect: info.rcMonitor,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    1
}

fn monitors() -> Vec<Monitor> {
    let mut items: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(monitor_cb),
            &mut items as *mut _ as isize,
        );
    }
    items.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    items
}

unsafe extern "system" fn window_cb(window: HWND, data: LPARAM) -> i32 {
    if unsafe { IsWindowVisible(window) } != 0 {
        let (offers, selected, result) = unsafe {
            &mut *(data as *mut (&WindowOffers, Option<&Binding>, Vec<(WindowId, String)>))
        };
        let hwnd = window as usize as u32;
        let mut title = [0; 512];
        let selected = selected
            .filter(|binding| binding.mark.id.hwnd() == hwnd)
            .map(|binding| binding.mark)
            .or_else(|| Binding::live_mark(hwnd));
        let id = offers.offer(hwnd, selected);
        let n = unsafe { GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32) };
        if n > 0 {
            result.push((id, String::from_utf16_lossy(&title[..n as usize])));
        }
    }
    1
}

pub(in crate::capture) fn targets(
    offers: &WindowOffers,
    selected: Option<&Binding>,
    library: &Path,
    settings: &clipp_protocol::Settings,
) -> Result<Vec<Choice>> {
    let mut result: Vec<_> = monitors()
        .iter()
        .enumerate()
        .map(|(i, m)| Choice {
            id: format!("display:{i}"),
            label: format!(
                "Display {} · {} × {}",
                i + 1,
                m.rect.right - m.rect.left,
                m.rect.bottom - m.rect.top
            ),
        })
        .collect();
    if !offers.watching() {
        return Ok(result);
    }
    result.push(Choice {
        id: clipp_protocol::AUTO_GAME.into(),
        label: "Automatically detect a game".into(),
    });
    let mut choices: Vec<_> = window_choices(offers, selected)?
        .into_iter()
        .map(|(id, title)| {
            let game = super::games::executable(&format!("hwnd={}", id.hwnd())).and_then(|exe| {
                super::games::recognize(library, &exe)
                    .or_else(|| settings.preset_for(Some(&exe)).map(|p| p.name.clone()))
            });
            let recognized = game.is_some();
            let label = game.map_or(title, |name| format!("Game · {name}"));
            (
                recognized,
                Choice {
                    id: format!("window:{}", id.0),
                    label,
                },
            )
        })
        .collect();
    choices.sort_by_key(|(game, choice)| (!*game, choice.label.to_lowercase()));
    result.extend(choices.into_iter().map(|(_, choice)| choice));
    Ok(result)
}

fn window_choices(
    offers: &WindowOffers,
    selected: Option<&Binding>,
) -> Result<Vec<(WindowId, String)>> {
    offers.sync()?;
    for pass in 0..2 {
        let mut windows = (offers, selected, Vec::new());
        unsafe {
            EnumWindows(Some(window_cb), &mut windows as *mut _ as isize);
        }
        offers.sync()?;
        let count = windows.2.len();
        windows.2.retain(|(id, _)| offers.contains(*id));
        if pass == 0 && count != windows.2.len() {
            // A window changed during enumeration. Read its replacement's title and offer together.
            continue;
        }
        return Ok(windows.2);
    }
    Ok(Vec::new())
}

#[derive(Default)]
pub(crate) struct GameFinder {
    inspected: std::collections::HashSet<WindowId>,
    next_scan: Option<std::time::Instant>,
}

impl GameFinder {
    pub fn find(
        &mut self,
        offers: &WindowOffers,
        library: &Path,
        settings: &clipp_protocol::Settings,
    ) -> Result<Option<std::sync::Arc<Binding>>> {
        let now = std::time::Instant::now();
        if self.next_scan.is_some_and(|next| now < next) || !offers.watching() {
            return Ok(None);
        }
        self.next_scan = Some(now + std::time::Duration::from_secs(2));
        let windows = window_choices(offers, None)?;
        self.inspected.retain(|id| offers.contains(*id));
        for (id, _) in windows {
            if !self.inspected.insert(id) {
                continue;
            }
            let Some(exe) = super::games::executable(&format!("hwnd={}", id.hwnd())) else {
                continue;
            };
            if settings.preset_for(Some(&exe)).is_some()
                || super::games::recognize(library, &exe).is_some()
            {
                let mut target = format!("window:{}", id.0);
                if let Some(binding) = Binding::prepare(&mut target, None, offers)? {
                    return Ok(Some(binding));
                }
            }
        }
        Ok(None)
    }
}

pub(super) fn display(id: usize) -> Result<Selector> {
    let handle = monitors()
        .get(id)
        .context("The selected display is disconnected")?
        .handle;
    Ok(Selector::Display(handle))
}

pub(crate) fn available_space(dir: &Path) -> Result<u64> {
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut bytes, ptr::null_mut(), ptr::null_mut()) }
        == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(bytes)
}
