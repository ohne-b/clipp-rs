use super::{read_small, same_path, title_key};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn game(install: &Path, exe: &Path, exe_name: &str) -> Option<String> {
    let data = PathBuf::from(std::env::var_os("PROGRAMDATA")?);
    legacy_title(
        &data.join("Epic/EpicGamesLauncher/Data/Manifests"),
        install,
        exe,
        exe_name,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LegacyGame {
    display_name: String,
    install_location: PathBuf,
    launch_executable: PathBuf,
    #[serde(default)]
    app_categories: Vec<String>,
}

fn legacy_title(manifests: &Path, install: &Path, exe: &Path, exe_name: &str) -> Option<String> {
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
            && game.launch_executable.is_relative()
            && (same_path(&install.join(game.launch_executable), exe)
                || title_key(&game.display_name) == exe_name)
        {
            return Some(game.display_name);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_manifest_recognizes_the_named_game_only_in_its_install() {
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("rocketleague");
        let binary = install.join("Binaries/Win64/RocketLeague.exe");
        let manifest = serde_json::json!({
            "DisplayName": "Rocket League®", "AppCategories": ["games"],
            "InstallLocation": install, "LaunchExecutable": "Binaries/Win64/Launcher.exe"
        });
        fs::write(temp.path().join("game.item"), manifest.to_string()).unwrap();
        assert_eq!(
            legacy_title(temp.path(), &install, &binary, "rocketleague").as_deref(),
            Some("Rocket League®")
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
