use super::App;
use crate::{Dashboard, UpdateAction, UpdateView, platform::client::Job};
#[cfg(windows)]
use anyhow::{Context, Result, bail, ensure};
use clipp_protocol::{Command, UpdatePhase, UpdateStatus};
use std::path::Path;
#[cfg(windows)]
use std::path::{Component, PathBuf, Prefix};

impl App {
    pub(super) fn show_update(&mut self, ui: &Dashboard, status: UpdateStatus, fresh: bool) {
        if fresh {
            ui.set_update_error("".into());
        }
        self.update = for_dashboard(
            status,
            self.executable.as_deref(),
            self.registered_directory.as_deref(),
        );
        ui.set_update(update_view(&self.update));
        self.show_update_preferences(ui);
        if !std::mem::replace(&mut self.checked_on_launch, true) && check_on_launch(&self.update) {
            self.request_update(ui, Command::CheckForUpdates);
        }
    }

    fn show_update_preferences(&self, ui: &Dashboard) {
        ui.set_auto_check_updates(self.update.auto_check);
        ui.set_include_prereleases(self.update.allow_prereleases);
    }

    pub(super) fn request_update(&self, ui: &Dashboard, command: Command) {
        if ui.get_connected() && self.update.can_install && !ui.get_update_pending() {
            ui.set_update_error("".into());
            if self.send(ui, Job::Updater(command)) {
                ui.set_update_pending(true);
                return;
            }
        }
        self.show_update_preferences(ui);
    }

    pub(super) fn update_result(&self, ui: &Dashboard, result: Result<(), String>) {
        ui.set_update_pending(false);
        self.show_update_preferences(ui);
        if let Err(error) = result {
            ui.set_update_error(error.into());
        }
    }

    pub(super) fn update_action(&self, ui: &Dashboard, action: UpdateAction) {
        if ui.get_update().action != action {
            return;
        }
        let command = match action {
            UpdateAction::Download => Command::DownloadUpdate,
            UpdateAction::Cancel => Command::CancelUpdate,
            UpdateAction::Install => Command::InstallUpdate,
            UpdateAction::None => return,
        };
        self.request_update(ui, command);
    }

    #[cfg(windows)]
    pub(super) fn uninstall(&self, ui: &Dashboard) -> Result<()> {
        ensure!(self.update.installed, "This copy of clipp-rs is portable");
        ensure!(
            !ui.get_update_pending()
                && !ui.get_update().busy
                && !clipp_protocol::installation_in_progress(),
            "Wait for the current update to finish"
        );
        let registered = clipp_protocol::installed_directory()
            .context("Could not verify the registered clipp-rs installation")?;
        let dashboard = std::env::current_exe()?.canonicalize()?;
        ensure!(
            matches_executable(Some(&dashboard), &registered),
            "Open Settings from the installed copy to uninstall clipp-rs"
        );
        let uninstaller = registered.join("Uninstall.exe");
        let launch_path = setup_path(&uninstaller)?;
        ensure!(
            launch_path
                .symlink_metadata()
                .is_ok_and(|entry| entry.is_file())
                && launch_path
                    .canonicalize()
                    .is_ok_and(|path| path == uninstaller),
            "Uninstall.exe is missing from this installation"
        );
        std::process::Command::new(launch_path)
            .spawn()
            .context("Could not open the clipp-rs uninstaller")?;
        Ok(())
    }
}

#[cfg(windows)]
fn matches_executable(executable: Option<&Path>, directory: &Path) -> bool {
    executable.is_some_and(|path| path == directory.join("clipp-dashboard.exe"))
}

#[cfg(windows)]
pub(super) fn for_dashboard(
    mut status: UpdateStatus,
    executable: Option<&Path>,
    registered_directory: Option<&Path>,
) -> UpdateStatus {
    let engine_directory = status
        .install_dir
        .take()
        .filter(|dir| status.installed && matches_executable(executable, dir));
    status.can_install &= engine_directory.is_some();
    status.install_dir = engine_directory.or_else(|| {
        registered_directory
            .filter(|dir| matches_executable(executable, dir))
            .map(Path::to_path_buf)
    });
    status.installed = status.install_dir.is_some();
    if status.installed {
        status
    } else {
        UpdateStatus::default()
    }
}

#[cfg(windows)]
fn setup_path(canonical: &Path) -> Result<PathBuf> {
    let mut components = canonical.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        bail!("The installed location could not be verified");
    };
    let Prefix::VerbatimDisk(drive) = prefix.kind() else {
        bail!("The installed location must be on a local drive");
    };
    // The NSIS uninstaller compares its directory with the registered DOS path.
    Ok(PathBuf::from(format!("{}:", char::from(drive))).join(components.as_path()))
}

#[cfg(target_os = "linux")]
pub(super) fn for_dashboard(
    mut status: UpdateStatus,
    _executable: Option<&Path>,
    registered: Option<&Path>,
) -> UpdateStatus {
    let Some(location) = registered else {
        return UpdateStatus::default();
    };
    if status.install_dir.as_deref() != Some(location) {
        return UpdateStatus {
            installed: true,
            install_dir: Some(location.to_owned()),
            ..UpdateStatus::default()
        };
    }
    status.installed = true;
    status
}

fn check_on_launch(status: &UpdateStatus) -> bool {
    status.installed
        && status.can_install
        && status.auto_check
        && matches!(status.phase, UpdatePhase::Idle | UpdatePhase::UpToDate)
}

pub(super) fn update_view(status: &UpdateStatus) -> UpdateView {
    use UpdatePhase as Phase;
    let failed = status.phase == Phase::Error;
    let retry = matches!(status.phase, Phase::Cancelled | Phase::Error);
    let busy = matches!(
        status.phase,
        Phase::Checking | Phase::Downloading | Phase::Installing
    );
    let version = status.version.as_deref();
    #[cfg(windows)]
    let package_installer = false;
    #[cfg(target_os = "linux")]
    let package_installer = status.install_dir.as_deref() == Some(Path::new("/usr/lib/clipp-rs"));
    let label = match status.phase {
        Phase::Idle if !status.installed => "Portable build · update manually".into(),
        Phase::Idle if !status.can_install => "Update checking is unavailable".into(),
        Phase::Idle => "Ready to check for updates".into(),
        Phase::Checking => "Checking for updates…".into(),
        Phase::UpToDate => "You're up to date".into(),
        Phase::Available => {
            version.map_or("Update available".into(), |v| format!("v{v} is available"))
        }
        Phase::Downloading => "Downloading update…".into(),
        Phase::Ready => version.map_or("Ready to install".into(), |v| {
            format!("Ready to install v{v}")
        }),
        Phase::Installing if package_installer => "Opening package installer…".into(),
        Phase::Installing => "Preparing to install and restart…".into(),
        Phase::Cancelled => "Update cancelled".into(),
        Phase::Error => "Update couldn’t finish".into(),
    };
    let (action, action_label) = match status.phase {
        Phase::Available => (UpdateAction::Download, "Download"),
        Phase::Downloading => (UpdateAction::Cancel, "Cancel download"),
        Phase::Ready if package_installer => (UpdateAction::Install, "Open package installer"),
        Phase::Ready => (UpdateAction::Install, "Install and restart"),
        _ if retry && version.is_some() => (UpdateAction::Download, "Retry download"),
        _ => (UpdateAction::None, ""),
    };
    let (progress, progress_text) = if status.phase == Phase::Downloading {
        download_progress(status.downloaded, status.total)
    } else {
        (-1.0, String::new())
    };
    UpdateView {
        version: version.unwrap_or_default().into(),
        installed: status.installed,
        enabled: status.can_install,
        busy,
        details: if status.message == label {
            "".into()
        } else {
            status.message.as_str().into()
        },
        status: label.into(),
        failed,
        check_label: if retry && version.is_none() {
            "Retry check".into()
        } else {
            "Check for updates".into()
        },
        action,
        action_label: action_label.into(),
        progress,
        progress_text: progress_text.into(),
    }
}

fn download_progress(downloaded: u64, total: Option<u64>) -> (f32, String) {
    const MIB: f64 = 1024.0 * 1024.0;
    let downloaded_mib = downloaded as f64 / MIB;
    if let Some(total) = total.filter(|&total| total > 0) {
        let progress = (downloaded as f64 / total as f64).min(1.0);
        let total_mib = total as f64 / MIB;
        (
            progress as f32,
            format!(
                "{downloaded_mib:.1} / {total_mib:.1} MiB ({:.0}%)",
                progress * 100.0
            ),
        )
    } else {
        (-1.0, format!("{downloaded_mib:.1} MiB downloaded"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_opens_updates_only_for_a_connected_versioned_offer() -> anyhow::Result<()> {
        use crate::{AppPage, SettingsSection, app};
        use slint::{
            ComponentHandle, LogicalPosition,
            platform::{PointerEventButton, WindowEvent},
        };
        use std::sync::mpsc;

        let ui = crate::test_dashboard()?;
        let (tx, jobs) = mpsc::sync_channel(32);
        let _app = app::bind_dashboard(&ui, None, tx, mpsc::channel().1);
        ui.set_library_ready(true);
        ui.set_capture_source("Display 1".into());
        ui.window().set_size(slint::LogicalSize::new(1186., 800.));
        ui.show()?;
        let position = LogicalPosition::new(28., 637.); // One row above Settings.
        let button = PointerEventButton::Left;
        use UpdatePhase as Phase;
        for (phase, version, connected, visible) in [
            (Phase::Available, Some("0.2.0"), true, true),
            (Phase::Downloading, Some("0.2.0"), true, true),
            (Phase::Ready, Some("0.2.0"), true, true),
            (Phase::Error, Some("0.2.0"), true, true),
            (Phase::Cancelled, Some("0.2.0"), true, true),
            (Phase::Error, None, true, false),
            (Phase::Available, Some(""), true, false),
            (Phase::Available, Some("0.2.0"), false, false),
            (Phase::Checking, Some("0.2.0"), true, false),
            (Phase::Installing, Some("0.2.0"), true, false),
            (Phase::UpToDate, None, true, false),
        ] {
            ui.set_page(AppPage::Clips);
            ui.set_settings_section(SettingsSection::Capture);
            ui.set_connected(connected);
            ui.set_update(update_view(&UpdateStatus {
                phase,
                installed: true,
                can_install: true,
                version: version.map(str::to_owned),
                ..Default::default()
            }));
            let frame = ui.window().take_snapshot()?;
            if phase == Phase::Available
                && visible
                && let Some(path) = std::env::var_os("CLIPP_TEST_UPDATE_PNG")
            {
                image::save_buffer(
                    path,
                    frame.as_bytes(),
                    frame.width(),
                    frame.height(),
                    image::ColorType::Rgba8,
                )?;
            }
            ui.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
            assert_eq!(ui.get_page() == AppPage::Settings, visible, "{phase:?}");
            assert_eq!(
                ui.get_settings_section() == SettingsSection::Updates,
                visible
            );
        }
        assert!(!jobs.try_iter().any(|job| matches!(job, Job::Updater(_))));
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn setup_receives_a_local_drive_path() {
        assert_eq!(
            setup_path(Path::new(r"\\?\D:\My apps\clipp-rs\Uninstall.exe")).unwrap(),
            Path::new(r"D:\My apps\clipp-rs\Uninstall.exe")
        );
        assert!(setup_path(Path::new(r"\\?\UNC\server\share\Uninstall.exe")).is_err());
    }

    #[test]
    fn launch_check_skips_active_updates_and_preserves_offers() {
        let mut status = UpdateStatus::default();
        assert!(!check_on_launch(&status));
        status.installed = true;
        status.can_install = true;
        status.auto_check = true;
        assert!(check_on_launch(&status));
        status.phase = UpdatePhase::UpToDate;
        assert!(check_on_launch(&status));
        status.auto_check = false;
        assert!(!check_on_launch(&status));
        status.auto_check = true;
        status.phase = UpdatePhase::Available;
        assert!(!check_on_launch(&status));
    }

    #[test]
    #[cfg(windows)]
    fn verified_local_installation_still_exposes_uninstall_without_engine_status() {
        let directory = Path::new(r"\\?\D:\My apps\clipp-rs");
        let executable = directory.join("clipp-dashboard.exe");
        assert!(matches_executable(Some(executable.as_path()), directory));
        assert!(!matches_executable(
            Some(directory.join("clipp-portable.exe").as_path()),
            directory
        ));
        let status = for_dashboard(UpdateStatus::default(), Some(&executable), Some(directory));
        assert!(status.installed && !status.can_install);
        assert_eq!(status.install_dir.as_deref(), Some(directory));
        let copied = Path::new(r"\\?\D:\Portable\clipp-dashboard.exe");
        let status = for_dashboard(UpdateStatus::default(), Some(copied), Some(directory));
        assert!(!status.installed && !status.can_install);
    }

    #[test]
    fn update_view_exposes_the_right_retry_and_install_actions() {
        let mut status = UpdateStatus {
            phase: UpdatePhase::Error,
            message: "Download timed out".into(),
            ..UpdateStatus::default()
        };
        let view = update_view(&status);
        assert_eq!(view.check_label, "Retry check");
        assert_eq!(view.details, "Download timed out");
        assert!(view.action == UpdateAction::None);
        status.version = Some("0.2.0-beta.3".into());
        assert_eq!(update_view(&status).action_label, "Retry download");
        status.phase = UpdatePhase::Ready;
        let view = update_view(&status);
        assert!(view.action == UpdateAction::Install);
        assert_eq!(view.status, "Ready to install v0.2.0-beta.3");
    }

    #[test]
    fn download_progress_handles_unknown_totals_and_stays_in_range() {
        let mib = 1024 * 1024;
        assert_eq!(
            download_progress(mib * 2, None),
            (-1.0, "2.0 MiB downloaded".into())
        );
        assert_eq!(download_progress(mib * 2, Some(0)).0, -1.0);
        assert_eq!(
            download_progress(mib * 2, Some(mib * 4)),
            (0.5, "2.0 / 4.0 MiB (50%)".into())
        );
        assert_eq!(download_progress(mib * 5, Some(mib * 4)).0, 1.0);
    }
}
