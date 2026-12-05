mod icon;
mod registration;
mod steam;
pub(super) mod tracking;

pub(crate) use icon::icon_path;
pub(crate) use registration::register;
use serde::Deserialize;
use std::{
    collections::HashMap,
    ffi::OsString,
    fs,
    io::Read,
    os::windows::ffi::OsStringExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow},
    },
    Storage::FileSystem::GetDriveTypeW,
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
        IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW,
    },
};

// Use the very same native handle as WGC, including after monitor enumeration changes.
pub(crate) fn executable(selector: &str) -> Option<PathBuf> {
    let (kind, id) = selector.split_once('=')?;
    let id: usize = id.parse().ok()?;
    let window = match kind {
        "hwnd" => id as HWND,
        "hmonitor" => display_window(id)?,
        _ => return None,
    };
    window_executable(window)
}

fn window_executable(window: HWND) -> Option<PathBuf> {
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let result = process_path(process);
        CloseHandle(process);
        result
    }
}

pub(in crate::capture) fn process_path(
    process: windows_sys::Win32::Foundation::HANDLE,
) -> Option<PathBuf> {
    let mut buf = vec![0; 32768];
    let mut size = buf.len() as u32;
    (unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut size) } != 0)
        .then(|| OsString::from_wide(&buf[..size as usize]).into())
}

struct DisplayGame {
    monitor: usize,
    hwnd: usize,
    exe: PathBuf,
    game: tracking::Game,
}
impl DisplayGame {
    fn observed(monitor: usize, path: &Path, game: &tracking::Game) -> Option<Self> {
        let window = display_window(monitor)?;
        (window_executable(window).as_deref() == Some(path)).then(|| Self {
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
            && window_executable(hwnd).as_deref() == Some(self.exe.as_path())
    }
}

fn display_window(monitor: usize) -> Option<HWND> {
    fn on_monitor(hwnd: HWND, monitor: usize) -> bool {
        unsafe {
            !hwnd.is_null()
                && IsIconic(hwnd) == 0
                && IsWindowVisible(hwnd) != 0
                && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) as usize == monitor
        }
    }
    unsafe extern "system" fn top_window(hwnd: HWND, data: isize) -> i32 {
        let (monitor, found) = unsafe { &mut *(data as *mut (usize, HWND)) };
        if !on_monitor(hwnd, *monitor) {
            return 1;
        }
        unsafe {
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                4,
            );
            if cloaked != 0 || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
                return 1;
            }
        }
        *found = hwnd;
        0
    }
    let active = unsafe { GetForegroundWindow() };
    if on_monitor(active, monitor) {
        return Some(active);
    }
    // The foreground window may be on another display. Use the top visible application on this one.
    let mut result = (monitor, std::ptr::null_mut() as HWND);
    unsafe {
        EnumWindows(
            Some(top_window),
            (&mut result as *mut (usize, HWND)) as isize,
        );
    }
    (!result.1.is_null()).then_some(result.1)
}

fn local_drive(path: &Path) -> bool {
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    path.is_absolute() && matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6)
}

fn read_small(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

pub(crate) fn recognize(root: &Path, exe: &Path) -> Option<String> {
    if !local_drive(exe) {
        return None;
    }
    let custom = read_small(&root.join("custom-games.json"), 64 * 1024)
        .and_then(|bytes| serde_json::from_slice::<HashMap<String, String>>(&bytes).ok());
    let name = custom
        .and_then(|games| {
            let key = path_key(exe);
            let canonical = fs::canonicalize(exe).ok().map(|p| path_key(&p));
            games
                .into_iter()
                .find(|(path, _)| {
                    let candidate = path_key(Path::new(path));
                    candidate == key || canonical.as_ref() == Some(&candidate)
                })
                .map(|(_, name)| name)
        })
        .or_else(|| installed_title(exe))?;
    let name = name.trim();
    if !valid_name(name) {
        return None;
    }
    let _ = icon::cache(root, name, exe);
    Some(name.into())
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

fn path_key(path: &Path) -> String {
    normalized_path(path).to_string_lossy().to_lowercase()
}

fn normalized_path(path: &Path) -> PathBuf {
    let mut key = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::VerbatimDisk(letter) | Prefix::Disk(letter) => {
                    key.push(format!("{}:", letter as char))
                }
                _ => key.push(prefix.as_os_str()),
            },
            Component::ParentDir
                if matches!(key.components().next_back(), Some(Component::Normal(_))) =>
            {
                key.pop();
            }
            Component::ParentDir if !key.has_root() => key.push(".."),
            Component::ParentDir | Component::CurDir => {}
            Component::RootDir => key.push(r"\"),
            Component::Normal(part) => key.push(part),
        }
    }
    key
}

fn title_key(title: &str) -> String {
    title
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn installed_title(exe: &Path) -> Option<String> {
    let dir = exe.parent()?;
    let stem = exe.file_stem()?.to_str()?;
    let lower = stem.to_ascii_lowercase();
    let exe_name = title_key(lower.strip_suffix("-win64-shipping").unwrap_or(&lower));
    if matches!(
        exe_name.as_str(),
        "" | "game"
            | "client"
            | "gameclient"
            | "app"
            | "application"
            | "main"
            | "start"
            | "unrealgame"
            | "ue4game"
            | "ue5game"
    ) {
        return None;
    }
    if [
        "launcher",
        "updater",
        "crash",
        "unins",
        "setup",
        "helper",
        "editor",
        "redist",
        "benchmark",
    ]
    .iter()
    .any(|token| lower.contains(token))
    {
        return None;
    }
    let unity = dir.join("UnityPlayer.dll").is_file()
        && dir
            .join(format!("{stem}_Data/globalgamemanagers"))
            .is_file();
    let unreal = lower.ends_with("-win64-shipping")
        && dir.ends_with("Binaries/Win64")
        && dir.parent()?.parent()?.join("Content/Paks").is_dir();
    let godot = fs::File::open(exe.with_extension("pck"))
        .ok()
        .is_some_and(|mut f| {
            let mut head = [0; 4];
            f.read_exact(&mut head).is_ok() && head == *b"GDPC"
        });
    let layout = unity || unreal || godot;
    for folder in dir.ancestors().take(6).filter(|p| p.parent().is_some()) {
        if let Some(common) = folder.parent()
            && common
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("common"))
            && let Some(apps) = common.parent()
            && apps
                .file_name()
                .is_some_and(|s| s.eq_ignore_ascii_case("steamapps"))
        {
            return steam::game(apps, folder, exe, layout, &exe_name);
        }
        if folder.join(".egstore").is_dir()
            && let Some(data) = std::env::var_os("PROGRAMDATA")
            && let Some(name) = epic_title(
                &PathBuf::from(data).join("Epic/EpicGamesLauncher/Data/Manifests"),
                folder,
                exe,
                &exe_name,
            )
        {
            return Some(name);
        }
        if let Some(name) = gog_title(folder, exe, &exe_name) {
            return Some(name);
        }
    }
    if !layout {
        return None;
    }
    if unity
        && let Some(bytes) = read_small(&dir.join(format!("{stem}_Data/app.info")), 1024)
        && let Ok(info) = std::str::from_utf8(&bytes)
        && let Some(title) = info.lines().nth(1)
        && valid_name(title.trim())
    {
        return Some(title.trim().into());
    }
    Some(
        stem[..if unreal {
            stem.len() - "-Win64-Shipping".len()
        } else {
            stem.len()
        }]
            .into(),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct EpicGame {
    display_name: String,
    install_location: PathBuf,
    launch_executable: PathBuf,
    #[serde(default)]
    app_categories: Vec<String>,
}

fn epic_title(manifests: &Path, install: &Path, exe: &Path, exe_name: &str) -> Option<String> {
    for entry in fs::read_dir(manifests).ok()?.take(512).flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("item"))
        {
            continue;
        }
        if let Some(bytes) = read_small(&path, 128 * 1024)
            && let Ok(game) = serde_json::from_slice::<EpicGame>(&bytes)
            && game
                .app_categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case("games"))
            && same_path(install, &game.install_location)
            && game.launch_executable.is_relative()
            && (same_path(&install.join(game.launch_executable), exe)
                || title_key(&game.display_name) == exe_name)
        {
            return Some(game.display_name);
        }
    }
    None
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GogGame {
    name: String,
    play_tasks: Vec<GogTask>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GogTask {
    #[serde(default)]
    is_primary: bool,
    path: Option<PathBuf>,
}

fn gog_title(dir: &Path, exe: &Path, exe_name: &str) -> Option<String> {
    for entry in fs::read_dir(dir).ok()?.take(128).flatten() {
        let filename = entry.file_name();
        let name = filename.to_string_lossy();
        if !name.starts_with("goggame-") || !name.ends_with(".info") {
            continue;
        }
        if let Some(bytes) = read_small(&entry.path(), 64 * 1024)
            && let Ok(game) = serde_json::from_slice::<GogGame>(
                bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes),
            )
            && game.play_tasks.iter().any(|task| {
                task.is_primary
                    && task.path.as_ref().is_some_and(|p| {
                        p.is_relative()
                            && (same_path(&dir.join(p), exe) || title_key(&game.name) == exe_name)
                    })
            })
        {
            return Some(game.name);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires local game and desktop-application executables"]
    fn installed_game_metadata_and_icon() {
        let exe = PathBuf::from(std::env::var_os("CLIPP_TEST_GAME_EXE").unwrap());
        let application = PathBuf::from(std::env::var_os("CLIPP_TEST_APPLICATION_EXE").unwrap());
        let expected = std::env::var("CLIPP_TEST_GAME_NAME").unwrap();
        let root = tempfile::tempdir().unwrap();
        assert_eq!(
            recognize(root.path(), &exe).as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(recognize(root.path(), &application), None);
        let file =
            std::io::BufReader::new(fs::File::open(icon_path(root.path(), &expected)).unwrap());
        let reader = png::Decoder::new(file).read_info().unwrap();
        assert_eq!(reader.info().size(), (128, 128));
        assert_eq!(reader.info().color_type, png::ColorType::Rgba);
    }

    #[test]
    fn launcher_metadata_recognizes_the_named_game_only_in_its_install() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("rocketleague");
        let binary = install.join("Binaries/Win64/RocketLeague.exe");
        let manifest = serde_json::json!({
            "DisplayName": "Rocket League®", "AppCategories": ["games"],
            "InstallLocation": install, "LaunchExecutable": "Binaries/Win64/Launcher.exe"
        });
        fs::write(temp.path().join("game.item"), manifest.to_string()).unwrap();
        assert_eq!(
            epic_title(temp.path(), &install, &binary, "rocketleague").as_deref(),
            Some("Rocket League®")
        );
        assert_eq!(
            epic_title(temp.path(), temp.path(), &binary, "rocketleague"),
            None
        );
        assert_eq!(
            epic_title(
                temp.path(),
                &install,
                &binary.with_file_name("Chat.exe"),
                "chat"
            ),
            None
        );

        fs::create_dir_all(&install).unwrap();
        fs::write(
            install.join("goggame-1.info"),
            br#"{"name":"Sky Pilot","playTasks":[{"isPrimary":true,"path":"Game.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(
            installed_title(&install.join("SkyPilot.exe")).as_deref(),
            Some("Sky Pilot")
        );
        assert_eq!(installed_title(&install.join("Game.exe")), None);
        assert_eq!(
            installed_title(&install.join("Game-Win64-Shipping.exe")),
            None
        );
    }

    #[test]
    fn only_a_registered_executable_or_game_install_gets_a_title() {
        let scope = tempfile::tempdir().unwrap();
        let root = scope.path();
        let exe = root.join("Pilot.exe");
        fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        assert!(recognize(root, &exe).is_none());
        fs::write(
            root.join("goggame-123.info"),
            br#"{"name":"Sky Pilot","playTasks":[{"isPrimary":true,"path":"Pilot.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(recognize(root, &exe).as_deref(), Some("Sky Pilot"));
        assert!(recognize(root, &root.join("Browser.exe")).is_none());
        let config = root.join("custom-games.json");
        let legacy = format!(r"\\?\{}\child\..\PILOT.exe", root.display());
        fs::write(
            &config,
            serde_json::to_vec(&HashMap::from([(legacy, "Earlier name")])).unwrap(),
        )
        .unwrap();
        assert_eq!(recognize(root, &exe).as_deref(), Some("Earlier name"));
        let alias = root.join("folder/../Pilot.exe");
        register(root, &alias, "My Pilot").unwrap();
        assert_eq!(recognize(root, &exe).as_deref(), Some("My Pilot"));
        assert_eq!(
            serde_json::from_slice::<HashMap<String, String>>(&fs::read(&config).unwrap())
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            recognize(root, &fs::canonicalize(&exe).unwrap()).as_deref(),
            Some("My Pilot")
        );
        fs::write(&config, b"broken json").unwrap();
        assert!(register(root, &exe, "New name").is_err());
        assert_eq!(fs::read(config).unwrap(), b"broken json");
        assert!(recognize(root, Path::new(r"\\server\games\Pilot.exe")).is_none());
    }
}
