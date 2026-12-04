use super::launcher::{self, Signals};
use super::{
    installation::{self, Installation, lock},
    manifest::{self, CURRENT, SignedManifest, version},
};
use crate::{media_process::media_command, storage::data_root};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, OwnedHandle},
    path::Path,
};
use tempfile::TempDir;

const OUTCOME: &str = "update-result.json";
use clipp_protocol::installation::UPDATE_LOCK;

#[derive(Serialize, Deserialize)]
pub struct Outcome {
    pub success: bool,
    pub message: String,
}

pub fn write_json(root: &Path, name: &str, value: &impl Serialize) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    serde_json::to_writer(&mut tmp, value)?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join(name))?;
    Ok(())
}

pub fn take_outcome(root: &Path) -> Option<Outcome> {
    let path = root.join(OUTCOME);
    let file = lock(&path, false).ok()?;
    let outcome = serde_json::from_reader(file.take(4096)).ok();
    let _ = fs::remove_file(path);
    outcome
}

pub struct Prepared {
    child: OwnedHandle,
    signals: Signals,
    stage: TempDir,
    committed: bool,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.committed {
            // Only our newly spawned coordinator can be terminated; capture keeps running.
            unsafe {
                windows_sys::Win32::System::Threading::TerminateProcess(
                    self.child.as_raw_handle(),
                    1,
                );
                windows_sys::Win32::System::Threading::WaitForSingleObject(
                    self.child.as_raw_handle(),
                    2_000,
                );
            }
            if let Some(root) = self.stage.path().parent().and_then(Path::parent) {
                let _ = fs::remove_file(root.join(OUTCOME));
            }
        }
    }
}

impl Prepared {
    pub fn alive(&self) -> Result<()> {
        ensure!(
            unsafe {
                windows_sys::Win32::System::Threading::WaitForSingleObject(
                    self.child.as_raw_handle(),
                    0,
                )
            } == windows_sys::Win32::Foundation::WAIT_TIMEOUT,
            "The update helper closed"
        );
        Ok(())
    }
    pub fn commit(mut self) -> Result<()> {
        self.alive()?;
        launcher::reset(&self.signals.ready)?;
        launcher::signal(&self.signals.commit)?;
        launcher::wait_signal(&self.signals.ready, &self.child, 5_000)?;
        self.committed = true;
        self.stage.disable_cleanup(true);
        Ok(())
    }
}

fn digest(mut file: File) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(hash.finalize().into())
}

pub async fn prepare(
    stage: TempDir,
    version: &Version,
    signed: &SignedManifest,
) -> Result<Prepared> {
    let install = installation::running()?;
    let dir = stage.path().canonicalize()?;
    let _pins = installation::lock_directories(&dir)?;
    let source = install.dir.join("clipp-engine.exe");
    let helper = dir.join("coordinator.exe");
    let mut original = lock(&source, false)?;
    ensure!(
        crate::capture::available_space(&dir)?.saturating_sub(original.metadata()?.len())
            > crate::capture::FREE_SPACE_RESERVE,
        "Not enough space to prepare the update safely"
    );
    let mut copy = File::create_new(&helper)?;
    io::copy(&mut original, &mut copy)?;
    copy.sync_all()?;
    drop(copy);
    let image = lock(&helper, false)?;
    ensure!(
        digest(image.try_clone()?)? == digest(lock(&source, false)?)?,
        "Update helper copy differs from the engine"
    );
    File::create_new(dir.join("latest.json"))?.write_all(&signed.json)?;
    File::create_new(dir.join("latest.json.minisig"))?.write_all(signed.signature.as_bytes())?;
    let (child, signals) = launcher::coordinator(&helper, &format!("--update-helper {version}"))?;
    let prepared = Prepared {
        child,
        signals,
        stage,
        committed: false,
    };
    while !launcher::signalled(&prepared.signals.ready)? {
        prepared.alive()?;
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Ok(prepared)
}

fn limited(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    lock(path, false)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= limit,
        "Staged metadata exceeds its size limit"
    );
    Ok(bytes)
}

pub(super) fn authorized_install(
    parent_exit: impl FnOnce() -> Result<()>,
    committed: impl FnOnce() -> Result<bool>,
    install: impl FnOnce() -> Result<()>,
) -> Result<()> {
    parent_exit()?;
    ensure!(
        committed()?,
        "The recorder exited before authorizing installation"
    );
    install()
}

pub(super) fn verified_setup(
    stage: &Path,
    target: &Version,
    current: &Version,
    prereleases: bool,
    key: &minisign_verify::PublicKey,
) -> Result<File> {
    let signed = SignedManifest {
        json: limited(&stage.join("latest.json"), manifest::MANIFEST_LIMIT)?,
        signature: String::from_utf8(limited(
            &stage.join("latest.json.minisig"),
            manifest::SIGNATURE_LIMIT,
        )?)?,
    };
    let release = signed.authenticate(key, target)?;
    ensure!(
        release.eligible(current, prereleases),
        "Release is outside the configured channel"
    );
    let mut setup = lock(&stage.join("setup.exe"), false)?;
    release.verify_setup(&mut setup, key, || Ok(()))?;
    Ok(setup)
}

pub fn run(tag: &str, events: &str) -> Result<()> {
    let target = version(tag)?;
    let current = installation::registered()?;
    ensure!(
        current.version == version(CURRENT)? && target > current.version,
        "The installed version has changed"
    );
    let root = data_root()?.canonicalize()?;
    let me = std::env::current_exe()?.canonicalize()?;
    let stage = me.parent().context("Missing coordinator directory")?;
    ensure!(
        stage.parent() == Some(root.join("updates").as_path())
            && stage
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("job-"))
            && me == stage.join("coordinator.exe"),
        "Invalid coordinator location"
    );
    let _pins = installation::lock_directories(stage)?;
    let parent = installation::parent_engine(&current)?;
    ensure!(
        digest(lock(&me, false)?)? == digest(lock(&current.dir.join("clipp-engine.exe"), false)?)?,
        "Coordinator identity mismatch"
    );
    let transaction = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(UPDATE_LOCK))?;
    transaction
        .try_lock()
        .context("Another update is in progress")?;
    let prefs = super::Preferences::read(&root)?;
    let path = stage.join("setup.exe");
    let setup = verified_setup(
        stage,
        &target,
        &current.version,
        prefs.allow_prereleases,
        &manifest::public_key()?,
    )?;
    let signals = Signals::inherited(events)?;
    write_json(
        &root,
        OUTCOME,
        &Outcome {
            success: false,
            message: format!("Update to {target} was interrupted. Check for updates again."),
        },
    )?;
    launcher::signal(&signals.ready)?;
    // A normal tray quit or crash during preparation never authorizes setup or a relaunch.
    launcher::wait_signal(&signals.commit, &parent, u32::MAX)?;
    launcher::signal(&signals.ready)?;
    let mut reboot = false;
    let result = authorized_install(
        || installation::wait_exit(&parent, u32::MAX),
        || launcher::signalled(&signals.commit),
        || {
            installation::close_dashboards(&current.dir)?;
            ensure!(
                installation::registered()? == current,
                "Installation changed during the handoff"
            );
            let status = media_command(&launcher::launch_path(&path)?)
                .args(["/S", "/UPDATE"])
                .current_dir(launcher::launch_path(stage)?)
                .status()
                .context("Start Windows setup")?;
            if matches!(status.code(), Some(3010 | 1641)) {
                reboot = true;
                bail!("Restart Windows to finish updating to {target}");
            }
            ensure!(status.success(), "Windows setup failed ({status})");
            ensure!(
                installation::registered()?
                    == (Installation {
                        dir: current.dir.clone(),
                        version: target.clone()
                    }),
                "Setup did not register the expected version in the original folder"
            );
            Ok(())
        },
    );
    let message = match &result {
        Ok(()) => format!("Updated to {target}"),
        Err(e) if reboot => e.to_string(),
        Err(e) => format!("Update failed. {e:#}"),
    };
    let saved = write_json(
        &root,
        OUTCOME,
        &Outcome {
            success: result.is_ok(),
            message,
        },
    );
    drop(setup);
    let _ = fs::remove_file(path);
    drop(transaction);
    if reboot {
        return saved;
    }
    let registered = installation::registered()?;
    if registered.dir == current.dir
        && (registered.version == current.version || registered.version == target)
    {
        let directory = launcher::launch_path(&registered.dir)?;
        media_command(&directory.join("clipp-engine.exe"))
            .arg("--background")
            .current_dir(&directory)
            .spawn()?;
        media_command(&directory.join("clipp-dashboard.exe"))
            .current_dir(&directory)
            .spawn()?;
    } else {
        bail!("The installation moved during setup. Open clipp-rs from the Start menu.");
    }
    saved?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancelled_coordinator_is_reaped_without_waiting_for_its_readiness() -> Result<()> {
        let root = tempfile::tempdir()?;
        let cache = root.path().join("updates");
        fs::create_dir(&cache)?;
        let stage = tempfile::tempdir_in(&cache)?;
        let (child, signals) = launcher::coordinator(
            &super::super::tests::staged_test_image(stage.path())?,
            "--exact updates::tests::inert_coordinator --skip",
        )?;
        let witness = child.try_clone()?;
        let pending = Prepared {
            child,
            signals,
            stage,
            committed: false,
        };
        drop(pending);
        assert!(launcher::signalled(&witness)?);
        Ok(())
    }

    #[test]
    fn helper_exit_during_recorder_drain_rejects_commit() -> Result<()> {
        let root = tempfile::tempdir()?;
        let cache = root.path().join("updates");
        fs::create_dir(&cache)?;
        let stage = tempfile::tempdir_in(cache)?;
        let (child, signals) = launcher::coordinator(
            &super::super::tests::staged_test_image(stage.path())?,
            "--exact updates::tests::inert_coordinator --skip",
        )?;
        launcher::wait_signal(&signals.ready, &child, 10_000)?;
        let prepared = Prepared {
            child,
            signals,
            stage,
            committed: false,
        };
        assert_ne!(
            unsafe {
                windows_sys::Win32::System::Threading::TerminateProcess(
                    prepared.child.as_raw_handle(),
                    1,
                )
            },
            0
        );
        installation::wait_exit(&prepared.child, 5_000)?;
        assert!(prepared.commit().is_err());
        Ok(())
    }
}
