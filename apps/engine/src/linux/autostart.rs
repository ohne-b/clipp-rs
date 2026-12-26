//! XDG autostart launches just the recorder. Source and test scopes never
//! modify the desktop's startup list.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

const MARKER: &str = "X-Clipp-Managed=true";

fn path() -> Result<PathBuf> {
    ensure!(
        clipp_protocol::scope()? == "app",
        "Autostart is disabled in test scopes"
    );
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .filter(|p| p.is_absolute())
        .context("Missing XDG configuration directory")?;
    Ok(config.join("autostart/clipp-rs.desktop"))
}

fn read(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
        Ok(meta) => {
            ensure!(
                meta.is_file() && meta.len() <= 16_384,
                "Unexpected autostart entry"
            );
            let data = fs::read_to_string(path)?;
            ensure!(
                data.lines().any(|line| line == MARKER),
                "This startup entry is managed outside clipp-rs"
            );
            Ok(Some(data))
        }
    }
}

pub fn enabled() -> Option<bool> {
    let entry = read(&path().ok()?).ok()?;
    Some(entry.is_some_and(|text| {
        !text.lines().any(|line| {
            matches!(
                line.trim(),
                "Hidden=true" | "X-GNOME-Autostart-enabled=false"
            )
        })
    }))
}

// Desktop entries unescape backslashes before parsing the quoted Exec
// argument. Percent signs introduce field codes, even inside quotes.
fn quote(program: &Path) -> Result<String> {
    let path = program
        .to_str()
        .context("Autostart requires a UTF-8 executable path")?;
    ensure!(
        program.is_absolute() && !path.chars().any(char::is_control),
        "Invalid executable path"
    );
    let mut out = String::from("\"");
    for ch in path.chars() {
        match ch {
            '\\' => out.push_str(r"\\\\"),
            '"' | '$' | '\u{60}' => {
                out.push_str(r"\\");
                out.push(ch);
            }
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    Ok(out)
}

pub fn set(enabled: bool) -> Result<()> {
    let path = path()?;
    if !enabled {
        return update(&path, None);
    }
    let engine = clipp_protocol::installation::engine_command()?;
    let mut command = quote(Path::new(engine.get_program()))?;
    for arg in engine.get_args() {
        ensure!(arg == "--engine", "Unexpected recorder argument");
        command.push_str(" --engine");
    }
    update(&path, Some(&command))
}

fn update(path: &Path, command: Option<&str>) -> Result<()> {
    let previous = read(path)?;
    if let Some(command) = command {
        let parent = path.parent().context("Missing startup directory")?;
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        writeln!(
            file,
            "[Desktop Entry]\nType=Application\nName=clipp-rs\nExec={command} --background\nTerminal=false\n{MARKER}"
        )?;
        file.as_file().sync_all()?;
        if previous.is_some() {
            file.persist(path)?;
        } else {
            file.persist_noclobber(path)?;
        }
    } else if previous.is_some() {
        fs::remove_file(path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_removes_managed_entries_and_quotes_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("autostart/clipp-rs.desktop");
        let command = quote(Path::new("/My %f App/clipp.AppImage"))?;
        assert_eq!(command, "\"/My %%f App/clipp.AppImage\"");
        assert!(quote(Path::new("/tmp/line\nbreak")).is_err());
        update(&path, Some(&command))?;
        assert!(
            read(&path)?
                .unwrap()
                .contains(&format!("Exec={command} --background"))
        );
        update(&path, None)?;
        assert!(!path.exists());
        fs::write(&path, "custom entry")?;
        assert!(update(&path, Some(&command)).is_err());
        assert!(update(&path, None).is_err());
        assert_eq!(fs::read_to_string(path)?, "custom entry");
        Ok(())
    }
}
