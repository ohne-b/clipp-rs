#[cfg_attr(windows, path = "windows/helper.rs")]
#[cfg_attr(target_os = "linux", path = "linux/helper.rs")]
mod helper;
#[cfg_attr(windows, path = "windows/installation.rs")]
#[cfg_attr(target_os = "linux", path = "linux/installation.rs")]
mod installation;
#[cfg(windows)]
#[path = "windows/launcher.rs"]
mod launcher;
mod manifest;
mod network;
#[cfg(all(test, windows))]
mod tests;

use crate::runtime::Event;
use anyhow::{Context, Result, bail, ensure};
use clipp_protocol::{UpdatePhase as Phase, UpdateStatus};
pub use helper::Prepared;
#[cfg(windows)]
pub use helper::run as run_helper;
use manifest::{CURRENT, public_key, version};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    future::Future,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::SyncSender,
    },
    thread,
    time::Duration,
};
use tempfile::TempDir;
use tokio::sync::watch;

const PREFS: &str = "update-settings.json";
const PREFS_LIMIT: u64 = 4096;

pub fn print_public_key() -> Result<()> {
    public_key()?;
    println!("{}", env!("CLIPP_UPDATE_PUBLIC_KEY"));
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    auto_check: bool,
    allow_prereleases: bool,
    #[serde(flatten, skip_deserializing)]
    extra: std::collections::BTreeMap<String, Box<serde_json::value::RawValue>>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            auto_check: true,
            allow_prereleases: false,
            extra: Default::default(),
        }
    }
}
impl Preferences {
    fn read(root: &Path) -> Result<Self> {
        match File::open(root.join(PREFS)) {
            Ok(file) => {
                let mut text = String::new();
                file.take(PREFS_LIMIT + 1).read_to_string(&mut text)?;
                ensure!(
                    text.len() as u64 <= PREFS_LIMIT,
                    "Invalid update preferences"
                );
                let json = text.strip_prefix('\u{feff}').unwrap_or(&text);
                // Validate known fields (including duplicates) before collecting
                // opaque values. Keeping raw JSON avoids rounding future IDs.
                let mut prefs: Self = serde_json::from_str(json)?;
                prefs.extra = serde_json::from_str(json)?;
                prefs.extra.remove("auto_check");
                prefs.extra.remove("allow_prereleases");
                Ok(prefs)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }
}

fn write_bytes(root: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(root.join(name))?;
    Ok(())
}

pub struct Staged {
    // Drop the sharing lock before TempDir attempts removal.
    locked: File,
    dir: TempDir,
}

type Offer = (Version, Vec<u8>);
pub enum Completion {
    Checked(Option<Offer>),
    Downloaded(Staged),
    Prepared(Prepared),
}

#[derive(Default)]
struct Progress {
    received: AtomicU64,
    length: AtomicU64,
}

async fn stage(
    cache: &Path,
    release: &manifest::Release,
    key: &minisign_verify::PublicKey,
    stop: watch::Receiver<bool>,
    progress: &Progress,
    response: reqwest::Response,
) -> Result<Staged> {
    fs::create_dir_all(cache)?;
    let _cache_lock = installation::lock(cache, true)?;
    let dir = tempfile::Builder::new()
        .prefix("job-")
        .rand_bytes(6)
        .tempdir_in(cache)?;
    #[cfg(windows)]
    let path = dir.path().join("setup.exe");
    #[cfg(target_os = "linux")]
    let path = dir.path().join("package");
    let mut file = File::create_new(&path)?;
    network::write_setup(
        response,
        &mut file,
        || crate::capture::available_space(cache),
        |bytes, total| {
            progress.length.store(total.unwrap_or(0), Relaxed);
            progress.received.store(bytes, Relaxed);
        },
    )
    .await?;
    file.sync_all()?;
    drop(file);
    let mut locked = installation::lock(&path, false)?;
    release.verify_setup(&mut locked, key, || {
        ensure!(!*stop.borrow(), "Update cancelled");
        Ok(())
    })?;
    Ok(Staged { locked, dir })
}

pub struct Updates {
    state: UpdateStatus,
    events: SyncSender<Event>,
    root: PathBuf,
    offer: Option<Offer>,
    staged: Option<Staged>,
    cancel: Option<watch::Sender<bool>>,
    progress: Arc<Progress>,
}

impl Updates {
    pub fn new(root: &Path, events: SyncSender<Event>) -> Self {
        let current = installation::running();
        let install_dir = current.as_ref().ok().map(|i| i.dir.clone());
        let eligible = current.and_then(|_| public_key());
        let prefs = Preferences::read(root);
        let prefs_error = prefs
            .as_ref()
            .err()
            .map(|e| format!("Could not read update preferences. {e}"));
        let prefs = prefs.unwrap_or(Preferences {
            auto_check: false,
            ..Default::default()
        });
        let mut state = UpdateStatus {
            installed: install_dir.is_some(),
            install_dir,
            can_install: eligible.is_ok(),
            message: eligible.err().map(|e| e.to_string()).unwrap_or_default(),
            auto_check: prefs.auto_check,
            allow_prereleases: prefs.allow_prereleases,
            ..Default::default()
        };
        if let Some(message) = prefs_error {
            state.phase = Phase::Error;
            state.message = message;
        }
        #[cfg(windows)]
        if let Some(outcome) = helper::take_outcome(root) {
            state.phase = if outcome.success {
                Phase::UpToDate
            } else {
                Phase::Error
            };
            state.message = outcome.message;
        }
        installation::clean_staging(root);
        Self {
            state,
            root: root.to_owned(),
            events,
            offer: None,
            staged: None,
            cancel: None,
            progress: Arc::default(),
        }
    }

    pub fn status(&self) -> UpdateStatus {
        let mut current = self.state.clone();
        current.downloaded = self.progress.received.load(Relaxed);
        let length = self.progress.length.load(Relaxed);
        current.total = (length > 0).then_some(length);
        current
    }

    fn idle(&self) -> Result<()> {
        ensure!(
            self.cancel.is_none(),
            "An update operation is still in progress"
        );
        Ok(())
    }

    fn available(&mut self) -> Result<()> {
        self.idle()?;
        let current = installation::running();
        self.state.install_dir = current.as_ref().ok().map(|install| install.dir.clone());
        self.state.installed = current.is_ok();
        let verified = current.and_then(|_| public_key()).map(|_| ());
        self.state.can_install = verified.is_ok();
        if let Err(e) = &verified {
            self.clear_offer();
            self.failed(e);
        }
        verified
    }

    pub fn preferences(&mut self, channel: Option<bool>, automatic: Option<bool>) -> Result<()> {
        self.idle()?;
        let mut next = Preferences::read(&self.root)?;
        next.allow_prereleases = channel.unwrap_or(self.state.allow_prereleases);
        next.auto_check = automatic.unwrap_or(self.state.auto_check);
        let bytes = serde_json::to_vec(&next)?;
        ensure!(
            bytes.len() as u64 <= PREFS_LIMIT,
            "Update preferences are too large"
        );
        write_bytes(&self.root, PREFS, &bytes)?;
        if self.state.allow_prereleases != next.allow_prereleases {
            self.clear_offer();
            self.state.phase = Phase::Idle;
            self.state.message.clear();
        }
        self.state.auto_check = next.auto_check;
        self.state.allow_prereleases = next.allow_prereleases;
        Ok(())
    }

    fn clear_offer(&mut self) {
        self.offer = None;
        self.staged = None;
        self.state.version = None;
        self.progress = Arc::default();
    }

    fn start<F, T>(&mut self, phase: Phase, seconds: u64, work: F) -> Result<()>
    where
        F: FnOnce(watch::Receiver<bool>, Arc<Progress>) -> T + Send + 'static,
        T: Future<Output = Result<Completion>>,
    {
        let (cancel, mut stop) = watch::channel(false);
        let events = self.events.clone();
        let progress = Arc::new(Progress::default());
        let active = progress.clone();
        let worker = thread::Builder::new().name("release-update".into()).spawn(move || {
            let result = (|| {
                let run = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
                let result = run.block_on(async {
                    let job = work(stop.clone(), active);
                    tokio::select! {
                        biased;
                        _ = stop.changed() => bail!("Update cancelled"),
                        r = tokio::time::timeout(Duration::from_secs(seconds), job) => r.context("Update operation timed out")?,
                    }
                });
                run.shutdown_timeout(Duration::from_millis(100));
                result
            })();
            let _ = events.send(Event::Updated(Box::new(result)));
        });
        if let Err(e) = worker {
            let e = anyhow::Error::from(e).context("Start the update worker");
            self.failed(&e);
            return Err(e);
        }
        self.cancel = Some(cancel);
        self.progress = progress;
        self.state.phase = phase;
        self.state.message.clear();
        Ok(())
    }

    pub fn check(&mut self) -> Result<()> {
        self.available()?;
        let channel = self.state.allow_prereleases;
        self.clear_offer();
        self.start(Phase::Checking, 20, move |_, _| async move {
            Ok(Completion::Checked(network::discover(channel).await?))
        })
    }

    fn offer_for_action(&mut self) -> Result<(Offer, manifest::Release)> {
        self.available()?;
        let offer = self
            .offer
            .as_ref()
            .context("Check for a newer release first")?;
        let release = manifest::parse(&offer.1, &offer.0)?;
        ensure!(
            release.eligible(&version(CURRENT)?, self.state.allow_prereleases),
            "Stale update offer"
        );
        Ok((offer.clone(), release))
    }

    pub fn download(&mut self) -> Result<()> {
        ensure!(
            matches!(
                self.state.phase,
                Phase::Available | Phase::Error | Phase::Cancelled
            ),
            "No update is awaiting download"
        );
        let (_, release) = self.offer_for_action()?;
        let root = self.root.clone();
        self.start(Phase::Downloading, 600, move |stop, progress| async move {
            installation::clean_staging(&root);
            let response = network::setup_response(&release).await?;
            Ok(Completion::Downloaded(
                stage(
                    &root.join("updates"),
                    &release,
                    &public_key()?,
                    stop,
                    &progress,
                    response,
                )
                .await?,
            ))
        })
    }

    pub fn install(&mut self) -> Result<()> {
        ensure!(
            self.state.phase == Phase::Ready,
            "Download and verify the update first"
        );
        let ((tag, json), _) = self.offer_for_action()?;
        let staged = self.staged.take().context("Verified setup is missing")?;
        self.start(Phase::Installing, 120, move |_, _| async move {
            let result = helper::prepare(staged.dir, &tag, &json).await;
            drop(staged.locked);
            Ok(Completion::Prepared(result?))
        })
    }

    pub fn cancel(&mut self) -> Result<()> {
        let active = self.cancel.as_ref().context("No active update to cancel")?;
        active.send_replace(true);
        self.state.message = "Cancelling update".into();
        Ok(())
    }

    pub fn failed(&mut self, e: &anyhow::Error) {
        self.staged = None;
        self.state.phase = Phase::Error;
        self.state.message = format!("{e:#}");
    }

    pub fn finish(&mut self, result: Result<Completion>) -> Option<Prepared> {
        let active = self.cancel.take()?;
        if *active.borrow() {
            self.state.phase = Phase::Cancelled;
            self.state.message = "Update cancelled".into();
            self.progress = Arc::default();
            return None;
        }
        match result {
            Ok(Completion::Checked(offer)) => {
                self.state.version = offer.as_ref().map(|(v, _)| v.to_string());
                self.state.phase = if offer.is_some() {
                    Phase::Available
                } else {
                    Phase::UpToDate
                };
                self.offer = offer;
            }
            Ok(Completion::Downloaded(staged)) => {
                self.staged = Some(staged);
                self.state.phase = Phase::Ready;
            }
            Ok(Completion::Prepared(prepared)) => match prepared.alive() {
                Ok(()) => return Some(prepared),
                Err(e) => self.failed(&e),
            },
            Err(e) => self.failed(&e),
        }
        None
    }
}
