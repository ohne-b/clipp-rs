use super::{read_small, same_path, title_key};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf},
};

pub(super) fn game(install: &Path, exe: &Path, exe_name: &str) -> Option<(String, Option<String>)> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && let Some(title) = launcher_title(
            &PathBuf::from(local).join("com.epicgames.eglv2"),
            install,
            exe,
            exe_name,
        )
    {
        return Some(title);
    }
    let data = PathBuf::from(std::env::var_os("PROGRAMDATA")?);
    legacy_title(
        &data.join("Epic/EpicGamesLauncher/Data/Manifests"),
        install,
        exe,
        exe_name,
    )
}

// Epic can start a bootstrapper, e.g. Launcher.exe opens RocketLeague.exe.
// Only accept a title match inside the verified installation.
fn matches_game(install: &Path, launch: &Path, exe: &Path, exe_name: &str, title: &str) -> bool {
    !launch.as_os_str().is_empty()
        && launch
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        && (same_path(&install.join(launch), exe) || title_key(title) == exe_name)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Installation {
    complete: bool,
    platform: String,
    dir: PathBuf,
    namespace: String,
    item_id: String,
    launch_executable: PathBuf,
}

// Keep unrelated catalog entries borrowed. Each may contain long descriptions and images.
#[derive(Deserialize)]
struct Catalog<'a> {
    #[serde(borrow)]
    items: HashMap<&'a str, &'a RawValue>,
}

fn launcher_title(
    data: &Path,
    install: &Path,
    exe: &Path,
    exe_name: &str,
) -> Option<(String, Option<String>)> {
    let list = read_small(&data.join("installations.jsonl"), 4 << 20)?;
    // The header, incomplete rows and unrelated records are independent of this game.
    let mut installs = list
        .split(|&b| b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Installation>(line).ok())
        .filter(|entry| {
            entry.complete
                && entry.platform.eq_ignore_ascii_case("Windows")
                && same_path(&entry.dir, install)
        })
        .peekable();
    installs.peek()?;

    let bytes = read_small(&data.join("cache/prod/catalog-cache.json"), 16 << 20)?;
    let catalog: Catalog = serde_json::from_slice(&bytes).ok()?;
    installs.find_map(|entry| {
        let cached = catalog.items.get(entry.item_id.as_str())?;
        let record: Value = serde_json::from_str(cached.get()).ok()?;
        let item = record.get("item")?;
        let title = item.get("title")?.as_str()?;
        let categories = item.get("categories")?.as_array()?;
        (item["id"] == entry.item_id
            && item["namespace"] == entry.namespace
            && categories.iter().any(|c| c["path"] == "games")
            && matches_game(install, &entry.launch_executable, exe, exe_name, title))
        .then(|| (title.to_owned(), Some(entry.item_id)))
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LegacyGame {
    display_name: String,
    catalog_item_id: Option<String>,
    install_location: PathBuf,
    launch_executable: PathBuf,
    #[serde(default)]
    app_categories: Vec<String>,
}

fn legacy_title(
    manifests: &Path,
    install: &Path,
    exe: &Path,
    exe_name: &str,
) -> Option<(String, Option<String>)> {
    for entry in fs::read_dir(manifests).ok()?.take(512).flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("item"))
        {
            continue;
        }
        if let Some(bytes) = read_small(&path, 128 * 1024)
            && let Ok(game) = serde_json::from_slice::<LegacyGame>(&bytes)
            && game
                .app_categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case("games"))
            && same_path(install, &game.install_location)
            && matches_game(
                install,
                &game.launch_executable,
                exe,
                exe_name,
                &game.display_name,
            )
        {
            return Some((game.display_name, game.catalog_item_id));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write_install(data: &Path, entry: &Value) {
        let rows = format!("{{\"version\":1,\"entries\":2}}\r\n{{broken\r\n{entry}\r\n");
        fs::write(data.join("installations.jsonl"), rows).unwrap();
    }

    fn write_catalog(data: &Path, category: &str) {
        let catalog = json!({"items": {
            "other": {"item": null},
            "game": {"item": {
                "id": "game", "namespace": "studio", "title": "Rocket League®",
                "categories": [{"path":"public"}, {"path":category}]
            }}
        }});
        fs::create_dir_all(data.join("cache/prod")).unwrap();
        fs::write(
            data.join("cache/prod/catalog-cache.json"),
            catalog.to_string(),
        )
        .unwrap();
    }

    #[test]
    fn launcher_matches_the_game_behind_a_bootstrapper_or_a_direct_launch() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let install = data.join("rocketleague");
        let lookup = |stem: &str| {
            let exe = install.join(format!("Binaries/Win64/{stem}.exe"));
            launcher_title(data, &install, &exe, &title_key(stem))
        };
        let mut entry = json!({
            "complete": true, "platform": "Windows", "dir": data.join("RocketLeague"),
            "namespace": "studio", "itemId": "game", "launchExecutable": "Binaries/Win64/Launcher.exe"
        });
        write_install(data, &entry);
        assert_eq!(lookup("RocketLeague"), None);
        write_catalog(data, "games");
        assert_eq!(
            lookup("RocketLeague"),
            Some(("Rocket League®".into(), Some("game".into())))
        );
        assert_eq!(lookup("Chat"), None);
        entry["launchExecutable"] = json!("binaries/win64/Pilot.exe");
        write_install(data, &entry);
        assert_eq!(
            lookup("Pilot"),
            Some(("Rocket League®".into(), Some("game".into())))
        );
    }

    #[test]
    fn launcher_requires_a_complete_matching_windows_game() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let install = data.join("rocketleague");
        let exe = install.join("RocketLeague.exe");
        let lookup = || launcher_title(data, &install, &exe, "rocketleague");
        let entry = json!({
            "complete": true, "platform": "Windows", "dir": install,
            "namespace": "studio", "itemId": "game", "launchExecutable": "RocketLeague.exe"
        });
        write_install(data, &entry);
        write_catalog(data, "applications");
        assert_eq!(lookup(), None);
        write_catalog(data, "games");
        assert_eq!(
            lookup(),
            Some(("Rocket League®".into(), Some("game".into())))
        );
        for (field, value) in [
            ("complete", json!(false)),
            ("platform", json!("Mac")),
            ("dir", json!(data.join("elsewhere"))),
            ("namespace", json!("different")),
            ("itemId", json!("other")),
            ("launchExecutable", json!("../RocketLeague.exe")),
            ("launchExecutable", json!(exe)),
        ] {
            let mut invalid = entry.clone();
            invalid[field] = value;
            write_install(data, &invalid);
            assert_eq!(lookup(), None, "{field}");
        }
    }

    #[test]
    fn legacy_manifest_recognizes_the_named_game_only_in_its_install() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("rocketleague");
        let binary = install.join("Binaries/Win64/RocketLeague.exe");
        let manifest = serde_json::json!({
            "DisplayName": "Rocket League®", "CatalogItemId": "epic-legacy", "AppCategories": ["games"],
            "InstallLocation": install, "LaunchExecutable": "Binaries/Win64/Launcher.exe"
        });
        fs::write(temp.path().join("game.item"), manifest.to_string()).unwrap();
        assert_eq!(
            legacy_title(temp.path(), &install, &binary, "rocketleague"),
            Some(("Rocket League®".into(), Some("epic-legacy".into())))
        );
        assert_eq!(
            legacy_title(temp.path(), temp.path(), &binary, "rocketleague"),
            None
        );
        assert_eq!(
            legacy_title(
                temp.path(),
                &install,
                &binary.with_file_name("Chat.exe"),
                "chat"
            ),
            None
        );
    }
}
