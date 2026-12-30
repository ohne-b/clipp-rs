use crate::{
    capture::{Binding, games, screenshot},
    ipc::Reply,
    media_process::media_dir,
    runtime::Event,
    storage::{Library, screenshot::stage},
};
use anyhow::{Result, bail};
use clipp_protocol::{ClipEdit, Command, RenderState, RenderStatus, TrashAction};
use serde_json::Value;
use std::{
    hash::{BuildHasher, RandomState},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) struct CopyRequest {
    requested: Instant,
    sequence: Option<u32>,
}

impl CopyRequest {
    pub fn new(sequence: Option<u32>) -> Arc<Self> {
        Arc::new(Self {
            requested: Instant::now(),
            sequence,
        })
    }

    pub fn current(request: &Weak<Self>, sequence: Option<u32>) -> bool {
        request.upgrade().is_some_and(|request| {
            request.requested.elapsed() < Duration::from_secs(10)
                && request.sequence == sequence
                && sequence != Some(0)
        })
    }

    fn copy(request: &Weak<Self>, path: &Path) -> bool {
        crate::clipboard::file(path, || {
            Self::current(request, crate::clipboard::sequence())
        })
    }
}

pub(crate) enum MediaJob {
    Import(PathBuf),
    Export { id: String, path: PathBuf },
    TrashBatch(TrashAction),
    Trash(String),
    Purge(String),
    Restore(String),
    Render(Box<ClipEdit>, Arc<Render>),
    Recording(PathBuf, String, Option<Weak<CopyRequest>>),
    Screenshot { path: PathBuf, game: Option<String> },
    Scan,
    Flush(mpsc::Sender<()>),
}
#[derive(Default)]
pub(crate) struct Render {
    cancelled: AtomicBool,
    progress: AtomicU32,
    result: std::sync::OnceLock<RenderState>,
}

impl Render {
    pub(crate) fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn progress(&self, percent: u32) {
        self.progress.store(percent.min(99), Ordering::Release);
    }
}

pub(crate) struct Media {
    token: u64,
    render: Option<Arc<Render>>,
    tx: SyncSender<MediaJob>,
    count: Arc<AtomicU32>,
    pub(crate) used_bytes: Arc<AtomicU64>,
    pub(crate) retention_days: Arc<AtomicU32>,
    pub(crate) budget_gib: Arc<AtomicU32>,
    pub(crate) revision: Arc<AtomicU64>,
    rescan: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
    events: SyncSender<Event>,
    screenshot: Option<thread::JoinHandle<()>>,
}
impl Media {
    pub(crate) fn new(library: Library, events: SyncSender<Event>, retention: u32) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<MediaJob>(8);
        let count = Arc::new(AtomicU32::new(0));
        let revision = Arc::new(AtomicU64::new(1));
        let rescan = Arc::new(AtomicBool::new(true));
        let (n, rev, scan) = (count.clone(), revision.clone(), rescan.clone());
        let used_bytes = Arc::new(AtomicU64::new(
            library.used_bytes().map_err(anyhow::Error::msg)?,
        ));
        let retention_days = Arc::new(AtomicU32::new(retention));
        let retention = retention_days.clone();
        let budget_gib = Arc::new(AtomicU32::new(0));
        let (used, budget) = (used_bytes.clone(), budget_gib.clone());
        let notices = events.clone();
        let thread = thread::Builder::new()
            .name("library".into())
            .spawn(move || {
                let refresh_usage = || {
                    if let Ok(bytes) = library.used_bytes() {
                        used.store(bytes, Ordering::Release);
                    }
                };
                let mut next_cleanup = Instant::now();
                loop {
                    if scan.swap(false, Ordering::AcqRel) {
                        if let Err(e) = library.recover() {
                            let _ = events
                                .try_send(Event::Notice(format!("Library recovery error: {e}")));
                        }
                        refresh_usage();
                        rev.fetch_add(1, Ordering::Release);
                    }
                    if Instant::now() >= next_cleanup {
                        let result = library.expire_trash(retention.load(Ordering::Acquire));
                        // A partial failure can also change the catalog and free space.
                        if !matches!(result, Ok(false)) {
                            refresh_usage();
                            rev.fetch_add(1, Ordering::Release);
                            if let Err(error) = result {
                                let _ = events.try_send(Event::Notice(format!(
                                    "Trash cleanup failed: {error}"
                                )));
                            }
                        }
                        next_cleanup = Instant::now() + Duration::from_secs(3600);
                    }
                    let job = match rx
                        .recv_timeout(next_cleanup.saturating_duration_since(Instant::now()))
                    {
                        Ok(job) => job,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    };
                    let saved_id = match &job {
                        MediaJob::Recording(path, ..) | MediaJob::Screenshot { path, .. } => path
                            .file_stem()
                            .and_then(|id| id.to_str())
                            .map(str::to_owned),
                        _ => None,
                    };
                    let result = match job {
                        MediaJob::Flush(done) => {
                            let _ = done.send(());
                            continue;
                        }
                        MediaJob::Scan => continue,
                        MediaJob::Recording(p, k, copy) => {
                            library.ingest_recording(&p, &k).map(|_| {
                                let name = p.file_name().unwrap_or_default().to_string_lossy();
                                match copy {
                                    None => format!("Saved {name}"),
                                    Some(request) if CopyRequest::copy(&request, &p) => {
                                        format!("Saved and copied {name}")
                                    }
                                    Some(_) => format!("Saved but couldn't copy {name}"),
                                }
                            })
                        }
                        MediaJob::Screenshot { path, game } => library
                            .save_screenshot(&path, game)
                            .map(|_| "Saved screenshot".into()),
                        MediaJob::Render(edit, job) => {
                            let state = match library.render(&edit, &job) {
                                Ok(state) => state,
                                Err(_) if job.cancelled() => RenderState::Cancelled,
                                Err(error) => RenderState::Failed(error),
                            };
                            // Publish the exact result separately from transient capture notices.
                            refresh_usage();
                            job.result.set(state).unwrap();
                            rev.fetch_add(1, Ordering::Release);
                            n.fetch_sub(1, Ordering::Release);
                            continue;
                        }
                        MediaJob::Import(path) => library.import(&path).map(|added| {
                            if added {
                                "Import complete".into()
                            } else {
                                "Already in the library".into()
                            }
                        }),
                        MediaJob::Export { id, path } => library
                            .export(&id, &path)
                            .map(|_| "Original file exported".into()),
                        MediaJob::TrashBatch(action) => library.trash_batch(action),
                        MediaJob::Trash(id) => library.trash(&id).map(|_| "Moved to Trash".into()),
                        MediaJob::Purge(id) => {
                            library.purge(&id).map(|_| "Deleted from Trash".into())
                        }
                        MediaJob::Restore(id) => {
                            library.restore(&id).map(|_| "Restored from Trash".into())
                        }
                    };
                    let result = result.and_then(|mut msg| {
                        let limit = budget.load(Ordering::Acquire);
                        let amount = if let Some(id) = saved_id {
                            let amount = library.enforce_budget(limit, &id)?;
                            if limit > 0 && amount > u64::from(limit) * (1 << 30) {
                                msg.push_str(". Storage limit reached. The new save was kept.");
                            }
                            amount
                        } else {
                            library.used_bytes()?
                        };
                        used.store(amount, Ordering::Release);
                        Ok(msg)
                    });
                    let text = result.unwrap_or_else(|e| {
                        // A failed batch or budget check can still have deleted some files.
                        refresh_usage();
                        format!("Library error: {e}")
                    });
                    rev.fetch_add(1, Ordering::Release);
                    n.fetch_sub(1, Ordering::Release);
                    let _ = events.try_send(Event::Notice(text));
                }
            })?;
        Ok(Self {
            token: 0,
            render: None,
            used_bytes,
            retention_days,
            budget_gib,
            tx,
            count,
            revision,
            rescan,
            thread,
            events: notices,
            screenshot: None,
        })
    }
    pub(crate) fn render_status(&self) -> RenderStatus {
        RenderStatus {
            token: self.token,
            state: self.render.as_ref().map_or(RenderState::Idle, |job| {
                job.result.get().cloned().unwrap_or_else(|| {
                    RenderState::Running(job.progress.load(Ordering::Acquire) as u8)
                })
            }),
        }
    }

    pub(crate) fn render(&mut self, edit: Box<ClipEdit>) -> Result<u64> {
        if matches!(&self.render, Some(job) if job.result.get().is_none()) {
            bail!("A clip is already being rendered");
        }
        // A dashboard can outlive the recorder. Start above legacy counters
        // and leave room to increment within JSON's exact integer range.
        const MAX_TOKEN: u64 = (1 << 53) - 1;
        let token = match self.token {
            0 => (RandomState::new().hash_one(std::process::id()) >> 13) | (1 << 51),
            MAX_TOKEN => bail!("Restart the recorder before rendering another clip"),
            previous => previous + 1,
        };
        let job = Arc::new(Render::default());
        self.enqueue(MediaJob::Render(edit, job.clone()))?;
        self.token = token;
        self.render = Some(job);
        Ok(self.token)
    }

    pub(crate) fn cancel_render(&self, token: u64) -> Result<()> {
        let Some(job) = self.render.as_ref().filter(|_| token == self.token) else {
            bail!("This render is no longer active");
        };
        job.cancelled.store(true, Ordering::Release);
        Ok(())
    }

    pub(crate) fn screenshot(
        &mut self,
        root: &Path,
        selector: screenshot::Screenshot,
        binding: Option<Arc<Binding>>,
    ) -> Result<()> {
        if self
            .screenshot
            .as_ref()
            .is_some_and(|job| !job.is_finished())
        {
            bail!("A screenshot is already being captured");
        }
        self.finish_screenshot();
        let executable = selector.executable();
        let root = root.to_owned();
        let path = stage(&root);
        let ffmpeg = media_dir()?.join(clipp_protocol::media::executable("ffmpeg"));
        let tx = self.tx.clone();
        let events = self.events.clone();
        let count = self.count.clone();
        self.count.fetch_add(1, Ordering::Relaxed);
        let job = thread::Builder::new()
            .name("screenshot".into())
            .spawn(move || {
                let _binding = binding;
                let result = screenshot::take(&ffmpeg, selector, &path).and_then(|_| {
                    let game = executable
                        .as_deref()
                        .and_then(|exe| games::recognize(&root, exe));
                    tx.send(MediaJob::Screenshot { path, game })
                        .map_err(|error| error.to_string())
                });
                if let Err(error) = result {
                    count.fetch_sub(1, Ordering::Release);
                    let _ = events.try_send(Event::Notice(format!("Screenshot error: {error}")));
                }
            });
        match job {
            Ok(job) => self.screenshot = Some(job),
            Err(error) => {
                self.count.fetch_sub(1, Ordering::Release);
                return Err(error.into());
            }
        }
        Ok(())
    }

    fn finish_screenshot(&mut self) {
        if let Some(job) = self.screenshot.take() {
            let _ = job.join();
        }
    }
    pub(crate) fn enqueue(&self, job: MediaJob) -> Result<()> {
        self.count.fetch_add(1, Ordering::Relaxed);
        if self.tx.try_send(job).is_err() {
            self.count.fetch_sub(1, Ordering::Relaxed);
            bail!("The library job queue is full")
        }
        Ok(())
    }
    pub(crate) fn pending_jobs(&self) -> u32 {
        self.count.load(Ordering::Acquire)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn rescan(&self) {
        self.rescan.store(true, Ordering::Release);
        let _ = self.tx.try_send(MediaJob::Scan);
    }

    pub(crate) fn finish(mut self) {
        self.finish_screenshot();
        drop(self.tx);
        let _ = self.thread.join();
    }
    pub(crate) fn flush(&mut self) -> Result<()> {
        self.finish_screenshot();
        let (done, drained) = mpsc::channel();
        self.tx
            .send(MediaJob::Flush(done))
            .map_err(|_| anyhow::anyhow!("Library worker stopped"))?;
        drained.recv()?;
        Ok(())
    }
}

pub(crate) fn library_reader(
    reader: Library,
    revision: Arc<AtomicU64>,
) -> Result<SyncSender<(Command, Reply)>> {
    let (tx, rx) = mpsc::sync_channel::<(Command, Reply)>(8);
    thread::Builder::new()
        .name("library queries".into())
        .spawn(move || {
            for (command, reply) in rx {
                if reply.is_closed() {
                    continue;
                }
                let result = (|| -> Result<Value, String> {
                    match command {
                        Command::Favorite { id, enabled } => {
                            reader.favorite(&id, enabled)?;
                            revision.fetch_add(1, Ordering::Release);
                            return Ok(serde_json::json!({"accepted": true}));
                        }
                        Command::Detail { id } => serde_json::to_value(reader.detail(&id)?),
                        Command::List {
                            trashed,
                            offset,
                            limit,
                        } if (1..=64).contains(&limit) => {
                            serde_json::to_value(reader.list(trashed, offset, limit)?)
                        }
                        Command::Games {
                            query,
                            offset,
                            limit,
                        } => serde_json::to_value(reader.games(&query, offset, limit)?),
                        Command::GameNames { trashed, after } => {
                            serde_json::to_value(reader.game_names(trashed, &after)?)
                        }
                        Command::Browse {
                            trashed,
                            offset,
                            limit,
                            query,
                            kind,
                            game,
                            mut games,
                            oldest_first,
                            largest_first,
                        } => {
                            if !game.is_empty() {
                                games.push(game);
                            }
                            serde_json::to_value(reader.browse(
                                trashed,
                                offset,
                                limit,
                                &query,
                                (&kind, &games),
                                (oldest_first, largest_first),
                            )?)
                        }
                        _ => return Err("Invalid library query".into()),
                    }
                    .map_err(|e| e.to_string())
                })();
                let _ = reply.send(result);
            }
        })?;
    Ok(tx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_cancel_cannot_reuse_a_previous_recorders_token() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let start = || {
            let library = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
            let mut media = Media::new(library, mpsc::sync_channel(1).0, 0).unwrap();
            // Hold the job in a fake queue so it cannot complete before Cancel.
            let (tx, rx) = mpsc::sync_channel(1);
            media.tx = tx;
            (media, rx)
        };
        let edit = || {
            Box::new(ClipEdit {
                id: "fixture".into(),
                start_us: 0,
                end_us: 1000,
                audio: None,
                crop: None,
                levels: vec![],
                quality: clipp_protocol::Quality::Balanced,
                limit_mb: None,
                output: clipp_protocol::EditOutput::Clipboard,
            })
        };
        let (mut first, _jobs) = start();
        let old = first.render(edit())?;
        first.finish();
        let (mut next, jobs) = start();
        let token = next.render(edit())?;
        let MediaJob::Render(_, job) = jobs.try_recv()? else {
            panic!("expected render")
        };
        assert_eq!(next.render_status().token, token);
        assert!((1 << 32..1 << 53).contains(&token));
        assert!(next.cancel_render(1).is_err());
        assert!(next.cancel_render(old).is_err());
        assert!(!job.cancelled());
        next.cancel_render(token)?;
        assert!(job.cancelled());
        // Cancellation is only a request until the worker publishes a result.
        job.progress(45);
        assert!(next.render(edit()).is_err());
        assert_eq!(next.render_status().state, RenderState::Running(45));
        job.result.set(RenderState::Cancelled).unwrap();
        assert_eq!(next.render_status().state, RenderState::Cancelled);
        assert_eq!(next.render(edit())?, token + 1);
        next.finish();
        Ok(())
    }
}
