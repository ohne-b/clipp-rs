use super::{hwnd, wide};
use crate::{Dashboard, Store};
use anyhow::{Context, Result};
use slint::ComponentHandle;
use std::{
    cell::Cell,
    ffi::OsStr,
    ops::Range,
    os::windows::io::{FromRawHandle, OwnedHandle},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
    },
    Graphics::{
        Dwm::{
            DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmDefWindowProc, DwmExtendFrameIntoClientArea,
            DwmSetWindowAttribute,
        },
        Gdi::{
            COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT, GetMonitorInfoW,
            GetSysColor, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
        },
    },
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        DataExchange::COPYDATASTRUCT,
        Threading::CreateMutexW,
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::{DRAWITEMSTRUCT, MARGINS, ODT_STATIC},
        HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
        Input::KeyboardAndMouse::{
            ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
            VK_ESCAPE,
        },
        Shell::{
            DefSubclassProc, ITaskbarList2, RemoveWindowSubclass, SetWindowSubclass, ShellExecuteW,
            TaskbarList,
        },
        WindowsAndMessaging::*,
    },
};
use windows::core::{BOOL, PCWSTR, w};

const REOPEN_MESSAGE: usize = 0x434c_4950;
const SUBCLASS_ID: usize = 1;

pub(crate) type InstanceMarker = Vec<u16>;

pub fn instance_marker() -> Result<Vec<u16>> {
    Ok(wide(OsStr::new(&format!(
        "ClippRS.Dashboard.{}",
        clipp_protocol::scope()?
    ))))
}

pub fn acquire_instance(marker: &[u16], clip_id: Option<&str>) -> Result<Option<OwnedHandle>> {
    let name = wide(OsStr::new(&format!(
        r"Local\{}",
        String::from_utf16_lossy(&marker[..marker.len() - 1])
    )));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let (handle, exists) = unsafe {
            let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()))?;
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            (OwnedHandle::from_raw_handle(handle.0), exists)
        };
        if !exists {
            return Ok(Some(handle));
        }
        drop(handle);
        if focus_existing(marker, clip_id) || Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(70));
    }
}

fn focus_existing(marker: &[u16], clip_id: Option<&str>) -> bool {
    struct Search {
        marker: PCWSTR,
        window: HWND,
    }
    unsafe extern "system" fn find(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search) };
        if unsafe { !GetPropW(hwnd, search.marker).is_invalid() } {
            search.window = hwnd;
            return false.into();
        }
        true.into()
    }
    let mut search = Search {
        marker: PCWSTR(marker.as_ptr()),
        window: HWND::default(),
    };
    unsafe {
        let _ = EnumWindows(Some(find), LPARAM(&mut search as *mut Search as isize));
        if search.window.is_invalid() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(search.window, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        let id = clip_id.unwrap_or("").as_bytes();
        let data = COPYDATASTRUCT {
            dwData: REOPEN_MESSAGE,
            cbData: id.len() as u32,
            lpData: id.as_ptr().cast_mut().cast(),
        };
        SendMessageTimeoutW(
            search.window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const _ as isize),
            SMTO_ABORTIFHUNG,
            1000,
            None,
        )
        .0 != 0
    }
}

pub struct InstanceWindow {
    hwnd: HWND,
    marker: Vec<u16>,
    _state: Rc<FrameState>,
}

struct FrameState {
    ui: slint::Weak<Dashboard>,
    shortcuts: Rc<super::shortcuts::Recorder>,
    pressed: Cell<u32>,
    hover: Cell<i32>,
    maximized: Cell<bool>,
    client_bounds: Cell<RECT>,
    fullscreen: Cell<Option<WindowedFrame>>,
}

#[derive(Clone, Copy)]
struct WindowedFrame {
    placement: WINDOWPLACEMENT,
    style: isize,
}

pub fn leave_player_fullscreen(ui: &Dashboard) {
    let store = ui.global::<Store>();
    if store.get_player_fullscreen() {
        store.invoke_toggle_fullscreen();
    }
}

impl FrameState {
    fn toggle_fullscreen(&self, hwnd: HWND, ui: &Dashboard) -> Result<()> {
        let store = ui.global::<Store>();
        if let Some(windowed) = self.fullscreen.take() {
            let result = windowed.restore(hwnd);
            store.set_player_fullscreen(false);
            return result;
        }
        if !ui.get_player_open() {
            return Ok(());
        }
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe {
            GetMonitorInfoW(
                MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                &mut monitor,
            )
            .ok()
            .context("Find the playback window's monitor")?;
            GetWindowPlacement(hwnd, &mut placement)
                .context("Save the playback window placement")?;
            let windowed = WindowedFrame {
                placement,
                style: GetWindowLongPtrW(hwnd, GWL_STYLE),
            };
            self.fullscreen.set(Some(windowed));
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                (windowed.style & !((WS_OVERLAPPEDWINDOW | WS_MAXIMIZE).0 as isize))
                    | WS_POPUP.0 as isize,
            );
            mark_fullscreen(hwnd, true);
            let rect = monitor.rcMonitor;
            if let Err(error) = SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            ) {
                self.fullscreen.set(None);
                windowed.restore(hwnd)?;
                return Err(error).context("Resize playback to the monitor");
            }
        }
        store.set_player_fullscreen(true);
        Ok(())
    }

    fn show_menu(&self, point: POINT) {
        use slint::winit_030::{WinitWindowAccessor, winit::dpi::PhysicalPosition};
        let _ = self.ui.upgrade_in_event_loop(move |ui| {
            ui.window()
                .with_winit_window(|w| w.show_window_menu(PhysicalPosition::new(point.x, point.y)));
        });
    }

    fn hover(&self, index: i32) {
        if self.hover.replace(index) != index {
            let _ = self
                .ui
                .upgrade_in_event_loop(move |ui| ui.set_caption_hover(index));
        }
    }

    fn hit(&self, hwnd: HWND, point: POINT) -> u32 {
        let Some(ui) = self.ui.upgrade() else {
            return HTCLIENT;
        };
        let mut rect = RECT::default();
        unsafe {
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return HTCLIENT;
            }
            let dpi = GetDpiForWindow(hwnd).max(96);
            let border = if IsZoomed(hwnd).as_bool() {
                0
            } else {
                GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi)
                    + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
            };
            let scale = ui.window().scale_factor();
            let physical = |length: f32| (length * scale).round() as i32;
            let frame = FrameBounds {
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
                border,
                caption: physical(ui.get_caption_height()),
                button: ui.get_caption_button_width() * scale,
                recorder_x: physical(ui.get_caption_controls_x())
                    ..physical(ui.get_caption_controls_right()),
                controls_y: physical(ui.get_caption_controls_top())
                    ..physical(ui.get_caption_controls_bottom()),
            };
            frame.hit(point.x - rect.left, point.y - rect.top)
        }
    }
}

impl WindowedFrame {
    fn restore(self, hwnd: HWND) -> Result<()> {
        unsafe {
            // SetWindowPlacement restores the maximized state as well as the normal bounds.
            SetWindowLongPtrW(hwnd, GWL_STYLE, self.style & !(WS_MAXIMIZE.0 as isize));
            mark_fullscreen(hwnd, false);
            let placement = SetWindowPlacement(hwnd, &self.placement);
            let frame = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            placement
                .and(frame)
                .context("Restore the playback window placement")
        }
    }
}

fn mark_fullscreen(hwnd: HWND, fullscreen: bool) {
    let corners = if fullscreen {
        DWMWCP_DONOTROUND
    } else {
        DWMWCP_ROUND
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corners.0 as *const i32).cast(),
            size_of::<i32>() as u32,
        );
        if let Ok(taskbar) =
            CoCreateInstance::<_, ITaskbarList2>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            && taskbar.HrInit().is_ok()
        {
            let _ = taskbar.MarkFullscreenWindow(hwnd, fullscreen);
        }
    }
}

struct FrameBounds {
    width: i32,
    height: i32,
    border: i32,
    caption: i32,
    button: f32,
    recorder_x: Range<i32>,
    controls_y: Range<i32>,
}
impl FrameBounds {
    fn hit(&self, x: i32, y: i32) -> u32 {
        if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
            return HTNOWHERE;
        }
        let left = x < self.border;
        let right = x >= self.width - self.border;
        let top = y < self.border;
        let bottom = y >= self.height - self.border;
        let button_left = |n: f32| (self.width as f32 - n * self.button).round() as i32;
        match (left, right, top, bottom) {
            (true, _, true, _) => HTTOPLEFT,
            (_, true, true, _) => HTTOPRIGHT,
            (true, _, _, true) => HTBOTTOMLEFT,
            (_, true, _, true) => HTBOTTOMRIGHT,
            (true, _, _, _) => HTLEFT,
            (_, true, _, _) => HTRIGHT,
            (_, _, true, _) => HTTOP,
            (_, _, _, true) => HTBOTTOM,
            _ if y >= self.caption => HTCLIENT,
            _ if x >= button_left(1.) => HTCLOSE,
            _ if x >= button_left(2.) => HTMAXBUTTON,
            _ if x >= button_left(3.) => HTMINBUTTON,
            _ if self.controls_y.contains(&y) && self.recorder_x.contains(&x) => HTCLIENT,
            _ => HTCAPTION,
        }
    }
}

fn caption_button(hit: u32) -> Option<i32> {
    match hit {
        HTMINBUTTON => Some(0),
        HTMAXBUTTON => Some(1),
        HTCLOSE => Some(2),
        _ => None,
    }
}

fn caption_action(hwnd: HWND, hit: u32) {
    let command = match hit {
        HTMINBUTTON => SC_MINIMIZE,
        HTMAXBUTTON if unsafe { IsZoomed(hwnd).as_bool() } => SC_RESTORE,
        HTMAXBUTTON => SC_MAXIMIZE,
        HTCLOSE => SC_CLOSE,
        _ => return,
    };
    unsafe {
        let _ = PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM(command as usize),
            LPARAM(0),
        );
    }
}

fn screen_point(lparam: LPARAM) -> POINT {
    POINT {
        x: lparam.0 as i16 as i32,
        y: (lparam.0 >> 16) as i16 as i32,
    }
}

fn drag_window(hwnd: HWND) {
    unsafe {
        let mut point = POINT::default();
        if GetCursorPos(&mut point).is_ok() {
            let _ = ReleaseCapture();
            let packed = ((point.y as u16 as usize) << 16) | point.x as u16 as usize;
            let _ = PostMessageW(
                Some(hwnd),
                WM_NCLBUTTONDOWN,
                WPARAM(HTCAPTION as usize),
                LPARAM(packed as isize),
            );
        }
    }
}

pub(crate) fn set_theme(ui: &Dashboard, choice: clipp_protocol::AppTheme) {
    let theme = ui.global::<crate::Theme>();
    if theme.get_selected() != choice as i32 {
        theme.set_selected(choice as i32);
        apply_colors(ui);
    }
}

fn apply_colors(ui: &Dashboard) {
    let theme = ui.global::<crate::Theme>();
    let Ok(hwnd) = hwnd(ui) else {
        return;
    };
    slint::private_unstable_api::re_exports::WindowInner::from_pub(ui.window())
        .context()
        .set_accent_color(theme.get_accent());
    let border = theme.get_border();
    let value = u32::from_le_bytes([border.red(), border.green(), border.blue(), 0]);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        );
    }
}

fn refresh_colors(ui: &Dashboard) {
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let enabled = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
            Default::default(),
        )
        .is_ok()
            && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
    };
    let theme = ui.global::<crate::Theme>();
    if enabled {
        let color = |index| {
            let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
            slint::Color::from_rgb_u8(r, g, b)
        };
        theme.set_system_background(color(COLOR_WINDOW));
        theme.set_system_text(color(COLOR_WINDOWTEXT));
        theme.set_system_accent(color(COLOR_HIGHLIGHT));
        theme.set_system_on_accent(color(COLOR_HIGHLIGHTTEXT));
    }
    theme.set_high_contrast(enabled);
    apply_colors(ui);
}

impl InstanceWindow {
    pub fn attach(ui: &Dashboard, marker: Vec<u16>) -> Result<Self> {
        let hwnd = hwnd(ui)?;
        let mut initial = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut initial)? };
        let state = Rc::new(FrameState {
            ui: ui.as_weak(),
            shortcuts: Default::default(),
            pressed: Cell::new(0),
            hover: Cell::new(-1),
            maximized: Cell::new(unsafe { IsZoomed(hwnd).as_bool() }),
            client_bounds: Cell::new(initial),
            fullscreen: Cell::new(None),
        });
        unsafe {
            SetWindowSubclass(
                hwnd,
                Some(instance_message),
                SUBCLASS_ID,
                Rc::as_ptr(&state) as usize,
            )
            .ok()
            .context("Attach dashboard window controls")?;
            if let Err(error) = SetPropW(
                hwnd,
                PCWSTR(marker.as_ptr()),
                Some(HANDLE(
                    std::ptr::NonNull::<std::ffi::c_void>::dangling().as_ptr(),
                )),
            ) {
                let _ = RemoveWindowSubclass(hwnd, Some(instance_message), SUBCLASS_ID);
                return Err(error.into());
            }
        }
        state.shortcuts.attach(ui);
        let guard = Self {
            hwnd,
            marker,
            _state: state,
        };
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                (style & !(WS_CAPTION.0 as isize))
                    | (WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0 as isize,
            );
            for (attribute, value) in [
                (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0),
                (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
            ] {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    attribute,
                    (&value as *const i32).cast(),
                    size_of::<i32>() as u32,
                );
            }
            refresh_colors(ui);
            let _ = DwmExtendFrameIntoClientArea(
                hwnd,
                &MARGINS {
                    cxLeftWidth: 1,
                    cxRightWidth: 1,
                    cyTopHeight: 1,
                    cyBottomHeight: 1,
                },
            );
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )?;
            ui.set_window_is_maximized(IsZoomed(hwnd).as_bool());
        }
        ui.on_window_minimize(move || caption_action(hwnd, HTMINBUTTON));
        ui.on_window_toggle_maximize(move || caption_action(hwnd, HTMAXBUTTON));
        ui.on_window_close(move || caption_action(hwnd, HTCLOSE));
        ui.on_window_drag(move || drag_window(hwnd));
        let weak = ui.as_weak();
        let open = move |target: &OsStr| {
            let path = wide(target);
            let result = unsafe {
                ShellExecuteW(
                    Some(hwnd),
                    w!("open"),
                    PCWSTR(path.as_ptr()),
                    None,
                    None,
                    SW_SHOWNORMAL,
                )
            };
            if result.0 as isize <= 32
                && let Some(ui) = weak.upgrade()
            {
                ui.set_message("Windows could not open this link or document".into());
            }
        };
        let open_discord = open.clone();
        ui.on_open_discord(move || open_discord(OsStr::new("https://discord.gg/fX5yC8CduV")));
        let open_source = open.clone();
        ui.on_open_repository(move || open_source(OsStr::new(env!("CARGO_PKG_REPOSITORY"))));
        let open_releases = open.clone();
        ui.on_release_notes(move || {
            open_releases(OsStr::new(concat!(
                env!("CARGO_PKG_REPOSITORY"),
                "/releases"
            )))
        });
        ui.on_open_notices(move || {
            let local = std::env::current_exe()
                .ok()
                .map(|exe| exe.with_file_name("THIRD-PARTY-NOTICES.txt"));
            if let Some(path) = local.filter(|path| path.is_file()) {
                open(path.as_os_str());
            } else {
                open(OsStr::new(concat!(
                    env!("CARGO_PKG_REPOSITORY"),
                    "/blob/main/NOTICE.md"
                )));
            }
        });
        let state = Rc::downgrade(&guard._state);
        ui.global::<Store>().on_toggle_fullscreen(move || {
            if let Some(state) = state.upgrade()
                && let Some(ui) = state.ui.upgrade()
                && let Err(error) = state.toggle_fullscreen(hwnd, &ui)
            {
                ui.set_message(error.to_string().into());
            }
        });
        Ok(guard)
    }
}

impl Drop for InstanceWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = RemovePropW(self.hwnd, PCWSTR(self.marker.as_ptr()));
            let _ = RemoveWindowSubclass(self.hwnd, Some(instance_message), SUBCLASS_ID);
        }
    }
}

unsafe extern "system" fn instance_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const FrameState) };
    let fullscreen = state.fullscreen.get().is_some();
    if fullscreen
        && matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN)
        && wparam.0 == usize::from(VK_ESCAPE.0)
    {
        let _ = state
            .ui
            .upgrade_in_event_loop(|ui| leave_player_fullscreen(&ui));
        return LRESULT(0);
    }
    if state.shortcuts.handle(&state.ui, message, wparam, lparam) {
        return LRESULT(0);
    }
    unsafe {
        let hit = wparam.0 as u32;
        match message {
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => {
                let _ = state.ui.upgrade_in_event_loop(|ui| refresh_colors(&ui));
            }
            WM_NCCALCSIZE | WM_NCPAINT => return LRESULT(0),
            WM_NCACTIVATE if !IsIconic(hwnd).as_bool() => {
                return DefSubclassProc(hwnd, message, wparam, LPARAM(-1));
            }
            WM_NCHITTEST if fullscreen => return LRESULT(HTCLIENT as isize),
            WM_NCHITTEST => return LRESULT(state.hit(hwnd, screen_point(lparam)) as isize),
            WM_GETMINMAXINFO if !fullscreen && lparam.0 != 0 => {
                let result = DefSubclassProc(hwnd, message, wparam, lparam);
                let mut monitor = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(
                    MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
                    &mut monitor,
                )
                .as_bool()
                {
                    let limits = &mut *(lparam.0 as *mut MINMAXINFO);
                    limits.ptMaxPosition = POINT {
                        x: monitor.rcWork.left - monitor.rcMonitor.left,
                        y: monitor.rcWork.top - monitor.rcMonitor.top,
                    };
                    limits.ptMaxSize = POINT {
                        x: monitor.rcWork.right - monitor.rcWork.left,
                        y: monitor.rcWork.bottom - monitor.rcWork.top,
                    };
                    limits.ptMinTrackSize.x = limits.ptMinTrackSize.x.min(limits.ptMaxSize.x);
                    limits.ptMinTrackSize.y = limits.ptMinTrackSize.y.min(limits.ptMaxSize.y);
                }
                return result;
            }
            WM_DRAWITEM if lparam.0 != 0 => {
                // The video host is our only owner-drawn static. Its old pixels
                // become visible while Windows moves the Media Foundation surface.
                let item = &*(lparam.0 as *const DRAWITEMSTRUCT);
                if item.CtlType == ODT_STATIC
                    && let Some(ui) = state.ui.upgrade()
                {
                    let r = item.rcItem;
                    super::backdrop::paint(
                        item.hDC,
                        [r.left, r.top, r.right - r.left, r.bottom - r.top],
                        ui.global::<crate::Theme>().get_player(),
                    );
                    return LRESULT(1);
                }
            }
            WM_WINDOWPOSCHANGED => {
                // WM_NCCALCSIZE makes the whole window our client. Track moves
                // too, so the next resize starts from the correct monitor position.
                let mut new = RECT::default();
                if GetWindowRect(hwnd, &mut new).is_ok() {
                    let old = state.client_bounds.replace(new);
                    let resized = old.right - old.left != new.right - new.left
                        || old.bottom - old.top != new.bottom - new.top;
                    if resized
                        && new.right > new.left
                        && new.bottom > new.top
                        && !IsIconic(hwnd).as_bool()
                        && let Some(ui) = state.ui.upgrade()
                    {
                        let theme = ui.global::<crate::Theme>();
                        let background = if ui.get_player_open() {
                            theme.get_player_controls()
                        } else {
                            theme.get_canvas()
                        };
                        super::backdrop::resize(hwnd, old, new, background);
                    }
                }
            }
            WM_SIZE => {
                let maximized = IsZoomed(hwnd).as_bool();
                if state.maximized.replace(maximized) != maximized {
                    let _ = state
                        .ui
                        .upgrade_in_event_loop(move |ui| ui.set_window_is_maximized(maximized));
                }
            }
            // Winit posts a dummy mouse move on captions, which interrupts the native modal drag loop.
            WM_NCLBUTTONDOWN if hit == HTCAPTION => {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            }
            WM_NCLBUTTONDBLCLK if hit == HTCAPTION => {
                caption_action(hwnd, HTMAXBUTTON);
                return LRESULT(0);
            }
            WM_NCRBUTTONUP if hit == HTCAPTION => {
                let mut point = screen_point(lparam);
                if ScreenToClient(hwnd, &mut point).as_bool() {
                    state.show_menu(point);
                }
                return LRESULT(0);
            }
            WM_SYSCOMMAND if hit & 0xfff0 == SC_KEYMENU && lparam.0 == 32 => {
                if fullscreen {
                    return LRESULT(0);
                }
                let y = state.ui.upgrade().map_or(0, |ui| {
                    (ui.get_caption_height() * ui.window().scale_factor()).round() as i32
                });
                state.show_menu(POINT { x: 0, y });
                return LRESULT(0);
            }
            WM_NCLBUTTONDOWN if caption_button(hit).is_some() => {
                state.pressed.set(hit);
                let _ = SetCapture(hwnd);
                return LRESULT(0);
            }
            WM_LBUTTONUP | WM_NCLBUTTONUP if state.pressed.get() != 0 => {
                let pressed = state.pressed.replace(0);
                let _ = ReleaseCapture();
                let mut cursor = POINT::default();
                if GetCursorPos(&mut cursor).is_ok() && state.hit(hwnd, cursor) == pressed {
                    caption_action(hwnd, pressed);
                }
                return LRESULT(0);
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if state.pressed.replace(0) != 0 && message == WM_CANCELMODE {
                    let _ = ReleaseCapture();
                }
                state.hover(-1);
            }
            WM_NCMOUSEMOVE | WM_NCMOUSELEAVE => {
                if message == WM_NCMOUSEMOVE {
                    state.hover(caption_button(hit).unwrap_or(-1));
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE | TME_NONCLIENT,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    });
                } else {
                    state.hover(-1);
                }
                let mut result = LRESULT(0);
                if DwmDefWindowProc(hwnd, message, wparam, lparam, &mut result).as_bool() {
                    return result;
                }
            }
            WM_MOUSEMOVE => {
                state.hover(-1);
                // The native video surface can consume Slint pointer moves.
                if fullscreen && let Some(ui) = state.ui.upgrade() {
                    ui.global::<Store>().set_fullscreen_pointer(lparam.0 as i32);
                }
            }
            _ => {}
        }
    }
    if message == WM_COPYDATA && lparam.0 != 0 {
        let info = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if info.dwData == REOPEN_MESSAGE && info.cbData <= 128 {
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            let id = if info.cbData == 0 {
                Some(String::new())
            } else if !info.lpData.is_null() {
                let id =
                    unsafe { std::slice::from_raw_parts(info.lpData.cast(), info.cbData as usize) };
                std::str::from_utf8(id).ok().map(str::to_owned)
            } else {
                None
            };
            if let Some(id) = id {
                let _ = state
                    .ui
                    .upgrade_in_event_loop(move |ui| ui.invoke_reopen(id.into()));
            }
            return LRESULT(1);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caption_controls_and_resize_share_the_window_bounds() {
        let mut frame = FrameBounds {
            width: 1200,
            height: 800,
            border: 8,
            caption: 48,
            button: 46.,
            recorder_x: 80..410,
            controls_y: 10..38,
        };
        for (x, y, hit) in [
            (0, 0, HTTOPLEFT),
            (1199, 0, HTTOPRIGHT),
            (0, 799, HTBOTTOMLEFT),
            (1199, 799, HTBOTTOMRIGHT),
            (400, 1, HTTOP),
            (400, 798, HTBOTTOM),
            (1, 300, HTLEFT),
            (1198, 300, HTRIGHT),
            (420, 18, HTCAPTION),
            (79, 10, HTCAPTION),
            (80, 9, HTCAPTION),
            (80, 10, HTCLIENT),
            (409, 37, HTCLIENT),
            (410, 37, HTCAPTION),
            (409, 38, HTCAPTION),
            (400, 47, HTCAPTION),
            (740, 24, HTCAPTION),
            (1040, 24, HTCAPTION),
            (1070, 18, HTMINBUTTON),
            (1130, 18, HTMAXBUTTON),
            (1180, 18, HTCLOSE),
            (400, 48, HTCLIENT),
            (-1, 15, HTNOWHERE),
        ] {
            assert_eq!(frame.hit(x, y), hit);
        }
        frame.border = 0;
        assert_eq!(frame.hit(1199, 0), HTCLOSE);
        assert_eq!(frame.hit(0, 0), HTCAPTION);
    }

    #[test]
    fn fractional_dpi_retains_control_edges_and_native_button_priority() {
        let frame = FrameBounds {
            width: 1500,
            height: 1000,
            border: 10,
            caption: 60,
            button: 57.5,
            recorder_x: 100..800,
            controls_y: 0..50,
        };
        for (x, y, hit) in [
            (100, 9, HTTOP),
            (99, 10, HTCAPTION),
            (100, 10, HTCLIENT),
            (1279, 49, HTCAPTION),
            (1280, 49, HTCAPTION),
            (1327, 49, HTCAPTION),
            (1327, 50, HTCAPTION),
            (1328, 49, HTMINBUTTON),
            (1385, 49, HTMAXBUTTON),
            (1442, 49, HTMAXBUTTON),
            (1443, 49, HTCLOSE),
            (100, 60, HTCLIENT),
        ] {
            assert_eq!(frame.hit(x, y), hit, "point ({x}, {y})");
        }
    }
}
