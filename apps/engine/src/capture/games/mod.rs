#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
use clipp_protocol::local_path as local_drive;
#[cfg(windows)]
use windows::local_drive;
#[cfg(windows)]
pub(in crate::capture) use windows::{executable, process_path};

use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
#[cfg(windows)]
mod epic;
#[cfg(windows)]
mod icon;
mod registration;
mod steam;
pub(super) mod tracking;

pub(crate) use clipp_protocol::icon_path;
pub(crate) use registration::register;
use serde::Deserialize;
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum StoreId {
    Steam(u32),
    Epic(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameKey {
    pub store: Option<StoreId>,
    pub executable: String,
}

pub(crate) fn recognize(root: &Path, exe: &Path) -> Option<String> {
    identify(root, exe).map(|(name, _)| name)
}

pub(super) fn automatic_candidate(
    root: &Path,
    settings: &clipp_protocol::Settings,
    exe: &Path,
) -> bool {
    // An explicit Off preset takes precedence over store and custom game matches.
    match settings.preset_for(Some(exe)) {
        Some(preset) => preset.mode != clipp_protocol::GameMode::Off,
        None => recognize(root, exe).is_some(),
    }
}

fn identify(root: &Path, exe: &Path) -> Option<(String, Option<StoreId>)> {
    if !local_drive(exe) {
        return None;
    }
    let custom = read_small(&root.join("custom-games.json"), 64 * 1024)
        .and_then(|bytes| serde_json::from_slice::<HashMap<String, String>>(&bytes).ok());
    let (name, store) = custom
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
        .map(|name| (name, None))
        .or_else(|| installed_title(exe))?;
    let name = name.trim();
    if !valid_name(name) {
        return None;
    }
    #[cfg(windows)]
    let _ = icon::cache(root, name, exe);
    Some((name.into(), store))
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

use clipp_protocol::{executable_key as path_key, normalized_path};

fn title_key(title: &str) -> String {
    title
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn installed_title(exe: &Path) -> Option<(String, Option<StoreId>)> {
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
    let unity = (dir.join("UnityPlayer.dll").is_file()
        || (cfg!(target_os = "linux") && dir.join("UnityPlayer.so").is_file()))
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
            return steam::game(apps, folder, exe, layout, &exe_name)
                .map(|(name, id)| (name, Some(StoreId::Steam(id))));
        }
        #[cfg(windows)]
        if folder.join(".egstore").is_dir()
            && let Some((name, id)) = epic::game(folder, exe, &exe_name)
        {
            return Some((name, id.map(|id| StoreId::Epic(id.to_ascii_lowercase()))));
        }
        if let Some(name) = gog_title(folder, exe, &exe_name) {
            return Some((name, None));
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
        return Some((title.trim().into(), None));
    }
    Some((
        stem[..if unreal {
            stem.len() - "-Win64-Shipping".len()
        } else {
            stem.len()
        }]
            .into(),
        None,
    ))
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
    fn automatic_capture_respects_presets_without_hiding_registered_games() {
        use clipp_protocol::{GameMode, GamePreset, Settings};

        let scope = tempfile::tempdir().unwrap();
        let root = scope.path();
        let exe = root.join("Pilot.exe");
        fs::write(&exe, []).unwrap();
        let mut settings = Settings::default();
        assert!(!automatic_candidate(root, &settings, &exe));
        settings.game_presets.push(GamePreset {
            executable: exe.clone(),
            name: "Pilot".into(),
            ..Default::default()
        });
        for mode in [GameMode::Clips, GameMode::Session] {
            settings.game_presets[0].mode = mode;
            assert!(automatic_candidate(root, &settings, &exe));
        }
        register(root, &exe, "Pilot").unwrap();
        settings.game_presets[0].mode = GameMode::Off;
        assert!(!automatic_candidate(root, &settings, &exe));
        assert_eq!(recognize(root, &exe).as_deref(), Some("Pilot"));
        settings.game_presets.clear();
        assert!(automatic_candidate(root, &settings, &exe));
    }

    #[test]
    #[cfg(windows)]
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
    fn gog_metadata_recognizes_the_named_game_only_in_its_install() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("sky-pilot");
        fs::create_dir_all(&install).unwrap();
        fs::write(
            install.join("goggame-1.info"),
            br#"{"name":"Sky Pilot","playTasks":[{"isPrimary":true,"path":"Game.exe"}]}"#,
        )
        .unwrap();
        assert_eq!(
            installed_title(&install.join("SkyPilot.exe")),
            Some(("Sky Pilot".into(), None))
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
        let legacy = if cfg!(windows) {
            format!(r"\\?\{}\child\..\PILOT.exe", root.display())
        } else {
            exe.display().to_string()
        };
        fs::write(
            &config,
            serde_json::to_vec(&HashMap::from([(legacy, "Earlier name")])).unwrap(),
        )
        .unwrap();
        assert_eq!(recognize(root, &exe).as_deref(), Some("Earlier name"));
        let alias = if cfg!(windows) {
            root.join("folder/../Pilot.exe")
        } else {
            exe.clone()
        };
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
