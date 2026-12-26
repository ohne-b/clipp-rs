use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};

const DEB_DIR: &str = "/usr/lib/clipp-rs";

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Package {
    AppImage(PathBuf),
    Debian,
}

impl Package {
    pub fn running() -> Result<Self> {
        let exe = std::env::current_exe()?.canonicalize()?;
        let dir = exe.parent().context("Missing program directory")?;
        if dir == Path::new(DEB_DIR) {
            return Ok(Self::Debian);
        }
        let appdir = std::env::var_os("APPDIR").context("Updates require a packaged build")?;
        ensure!(
            Path::new(&appdir).join("usr/lib/clipp-rs").canonicalize()? == dir,
            "This executable is outside the running AppImage"
        );
        let image = PathBuf::from(std::env::var_os("APPIMAGE").context("Missing AppImage path")?);
        ensure!(
            image.is_absolute() && image.symlink_metadata()?.is_file(),
            "Invalid AppImage path"
        );
        Ok(Self::AppImage(image.canonicalize()?))
    }

    // Different processes can have distinct temporary mounts of the same AppImage.
    pub fn location(&self) -> PathBuf {
        match self {
            Self::Debian => PathBuf::from(DEB_DIR),
            Self::AppImage(path) => path.clone(),
        }
    }

    pub fn platform(&self) -> &'static str {
        match self {
            Self::Debian => "linux-x86_64-deb",
            Self::AppImage(_) => "linux-x86_64-appimage",
        }
    }

    pub fn extension(&self) -> &'static str {
        match self {
            Self::Debian => "deb",
            Self::AppImage(_) => "AppImage",
        }
    }
}

pub fn installed_directory() -> Result<PathBuf> {
    Ok(Package::running()?.location())
}

pub fn installation_in_progress() -> bool {
    false
}

// Give each process its own AppImage mount. Closing the dashboard can
// unmount its copy while the recorder and its tray are still running.
pub fn engine_command() -> Result<std::process::Command> {
    sibling("clipp-engine")
}

pub fn dashboard_command() -> Result<std::process::Command> {
    sibling("clipp-dashboard")
}

fn sibling(file: &str) -> Result<std::process::Command> {
    use std::process::Command;
    if let Ok(Package::AppImage(image)) = Package::running() {
        let mut command = Command::new(image);
        command.env_remove("APPDIR").env_remove("APPIMAGE");
        if file == "clipp-engine" {
            command.arg("--engine");
        }
        return Ok(command);
    }
    Ok(Command::new(std::env::current_exe()?.with_file_name(file)))
}
