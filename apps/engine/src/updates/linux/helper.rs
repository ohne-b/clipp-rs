use super::{installation, manifest};
use anyhow::{Context, Result, ensure};
use clipp_protocol::installation::Package;
use semver::Version;
use std::{
    fs::{self, File, Permissions},
    io::{self, Seek},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Command,
};
use tempfile::{NamedTempFile, TempDir, TempPath};

pub struct Prepared {
    package: Package,
    replacement: TempPath,
    release: Box<manifest::Release>,
}

pub async fn prepare(stage: TempDir, version: &Version, json: &[u8]) -> Result<Prepared> {
    let package = installation::running()?.package;
    let release = manifest::parse(json, version)?;
    let parent = match &package {
        Package::AppImage(image) => image.parent(),
        Package::Debian => stage.path().parent(),
    }
    .context("Missing update directory")?;
    // Keep the new image on the destination filesystem for an atomic rename.
    let mut copy = NamedTempFile::new_in(parent)?;
    io::copy(&mut File::open(stage.path().join("package"))?, &mut copy)?;
    copy.as_file_mut().rewind()?;
    release.verify_setup(copy.as_file(), &manifest::public_key()?, || Ok(()))?;
    if matches!(package, Package::AppImage(_)) {
        copy.as_file()
            .set_permissions(Permissions::from_mode(0o755))?;
    }
    copy.as_file().sync_all()?;
    Ok(Prepared {
        package,
        replacement: copy.into_temp_path(),
        release: Box::new(release),
    })
}

impl Prepared {
    pub fn alive(&self) -> Result<()> {
        ensure!(
            installation::running()?.package == self.package,
            "Installation changed during update"
        );
        Ok(())
    }

    pub fn commit(self) -> Result<()> {
        self.alive()?;
        let verified = installation::lock(&self.replacement, false)?;
        self.release
            .verify_setup(&verified, &manifest::public_key()?, || Ok(()))?;
        match self.package {
            Package::Debian => {
                // Leave the verified file available after the engine exits.
                // The system package installer owns authorization and installation.
                let path = self.replacement.with_file_name("clipp-rs-update.deb");
                self.replacement.persist(&path)?;
                Command::new("xdg-open")
                    .arg(path)
                    .spawn()
                    .context("Open the Linux package installer")?;
            }
            Package::AppImage(image) => {
                replace(&image, self.replacement, |path| {
                    Command::new(path)
                        .arg("--after-update")
                        .env_remove("APPDIR")
                        .env_remove("APPIMAGE")
                        .spawn()?;
                    Ok(())
                })?;
            }
        }
        Ok(())
    }
}

fn replace(image: &Path, next: TempPath, launch: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let parent = image.parent().context("Missing AppImage directory")?;
    let backup = tempfile::tempdir_in(parent)?;
    let old = backup.path().join("previous");
    fs::hard_link(image, &old)?;
    next.persist(image)?;
    if let Err(error) = launch(image) {
        fs::rename(old, image).context("Restore the previous AppImage")?;
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_launch_restores_the_original_image() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let image = dir.path().join("clipp.AppImage");
        fs::write(&image, b"old")?;
        let next = NamedTempFile::new_in(&dir)?.into_temp_path();
        fs::write(&next, b"new")?;
        let result = replace(&image, next, |path| {
            assert_eq!(fs::read(path)?, b"new");
            anyhow::bail!("launch failed")
        });
        assert!(result.is_err());
        assert_eq!(fs::read(image)?, b"old");
        Ok(())
    }
}
