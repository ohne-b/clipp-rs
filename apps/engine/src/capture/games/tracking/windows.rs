use super::*;
use crate::capture::games::windows::{display_window, window_identity};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
};
use windows_sys::Win32::{
    Foundation::WAIT_TIMEOUT,
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    },
};

struct PresenceGame {
    monitor: usize,
    pid: u32,
    process: OwnedHandle,
    key: GameKey,
}

impl PresenceGame {
    fn open(monitor: usize, pid: u32, path: &Path, key: &GameKey) -> Option<Self> {
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return None;
        }
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        // The metadata lookup runs asynchronously. Verify the sampled PID still matches.
        if super::super::process_path(process.as_raw_handle()).as_deref() != Some(path) {
            return None;
        }
        Some(Self {
            monitor,
            pid,
            process,
            key: key.clone(),
        })
    }

    fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }
}

struct DisplayGame {
    monitor: usize,
    hwnd: usize,
    exe: PathBuf,
    game: Game,
}
impl DisplayGame {
    fn observed(monitor: usize, path: &Path, game: &Game) -> Option<Self> {
        let window = display_window(monitor)?;
        (super::super::windows::window_executable(window).as_deref() == Some(path)).then(|| Self {
            monitor,
            hwnd: window as usize,
            exe: path.into(),
            game: game.clone(),
        })
    }
    fn still_open(&self, monitor: usize) -> bool {
        let hwnd = self.hwnd as HWND;
        self.monitor == monitor
            && unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) } as usize == monitor
            && super::super::windows::window_executable(hwnd).as_deref() == Some(self.exe.as_path())
    }
}

#[derive(Default)]
pub(super) struct Desktop {
    display_game: Option<DisplayGame>,
    pub(super) display_pid: Option<u32>,
    presence_game: Option<PresenceGame>,
}

impl Detector {
    pub(super) fn sample_source(&mut self, selector: Selector) -> Option<PathBuf> {
        match selector {
            Selector::Display(monitor) => {
                let observed = display_window(monitor)
                    .and_then(|hwnd| window_identity(hwnd).map(|(path, pid)| (hwnd, path, pid)));
                self.desktop.display_pid = observed.as_ref().map(|(_, _, pid)| *pid);
                if let Some((hwnd, exe, _)) = &observed
                    && let Some(game) = self.game(Some(exe))
                {
                    self.desktop.display_game = Some(DisplayGame {
                        monitor,
                        hwnd: *hwnd as usize,
                        exe: exe.clone(),
                        game: game.clone(),
                    });
                }
                observed.map(|(_, path, _)| path)
            }
            Selector::Window(_) => {
                self.desktop.display_pid = None;
                self.desktop.display_game = None;
                selector.executable()
            }
        }
    }
    // Only Discord follows a background process. Clip tagging and presets still
    // follow the actual capture sample.
    pub fn presence_key(&mut self, selector: Option<Selector>) -> Option<&GameKey> {
        let path = self
            .sample
            .as_ref()
            .filter(|(target, _, _)| Some(*target) == selector)
            .and_then(|(_, _, path)| path.as_deref());
        let Some(Selector::Display(monitor)) = selector else {
            self.desktop.presence_game = None;
            return self.game(path).map(|game| &game.key);
        };
        if self
            .desktop
            .presence_game
            .as_ref()
            .is_some_and(|g| g.monitor != monitor || !g.running())
        {
            self.desktop.presence_game = None;
        }
        if let (Some(path), Some(pid)) = (path, self.desktop.display_pid)
            && let Some(game) = self.game(Some(path))
            && self
                .desktop
                .presence_game
                .as_ref()
                .is_none_or(|g| g.pid != pid || g.key != game.key)
        {
            self.desktop.presence_game = PresenceGame::open(monitor, pid, path, &game.key);
        }
        self.game(path)
            .map(|game| &game.key)
            .or_else(|| self.desktop.presence_game.as_ref().map(|g| &g.key))
    }

    pub fn status_game(&mut self, selector: Option<Selector>) -> Option<(PathBuf, Game)> {
        let selector = selector?;
        let exe = self.sample(selector);
        let current = self.game(exe.as_deref()).cloned();
        let Selector::Display(monitor) = selector else {
            self.desktop.display_game = None;
            return exe.zip(current);
        };
        // Desktop clips follow what's visible. The status can also identify the game behind the dashboard.
        if self
            .desktop
            .display_game
            .as_ref()
            .is_some_and(|g| !g.still_open(monitor))
        {
            self.desktop.display_game = None;
        }
        if let (Some(path), Some(game)) = (exe.as_ref(), current.as_ref())
            && self
                .desktop
                .display_game
                .as_ref()
                .is_none_or(|g| &g.exe != path || g.game.name != game.name)
        {
            self.desktop.display_game = DisplayGame::observed(monitor, path, game);
        }
        exe.zip(current).or_else(|| {
            self.desktop
                .display_game
                .as_ref()
                .map(|g| (g.exe.clone(), g.game.clone()))
        })
    }
}
