use crate::{ipc::Reply, runtime::Event, storage::Library};
use anyhow::{Result, bail};
use clipp_protocol::Command;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
};

pub(crate) enum MediaJob {
    Command(Command),
    Recording(PathBuf, String),
    Scan,
    Flush(mpsc::Sender<()>),
}
pub(crate) struct Media {
    tx: SyncSender<MediaJob>,
    count: Arc<AtomicU32>,
    revision: Arc<AtomicU64>,
    rescan: Arc<AtomicBool>,
    thread: thread::JoinHandle<()>,
}
impl Media {
    pub(crate) fn new(library: Library, events: SyncSender<Event>) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<MediaJob>(8);
        let count = Arc::new(AtomicU32::new(0));
        let revision = Arc::new(AtomicU64::new(1));
        let rescan = Arc::new(AtomicBool::new(true));
        let (n, rev, scan) = (count.clone(), revision.clone(), rescan.clone());
        let thread = thread::Builder::new()
            .name("library".into())
            .spawn(move || {
                loop {
                    if scan.swap(false, Ordering::AcqRel) {
                        if let Err(e) = library.recover() {
                            let _ = events
                                .try_send(Event::Notice(format!("Library recovery error: {e}")));
                        }
                        rev.fetch_add(1, Ordering::Release);
                    }
                    let Ok(job) = rx.recv() else { break };
                    if let MediaJob::Flush(done) = job {
                        let _ = done.send(());
                        continue;
                    }
                    if matches!(job, MediaJob::Scan) {
                        continue;
                    }
                    let result = match job {
                        MediaJob::Recording(p, k) => library.ingest_recording(&p, &k).map(|_| {
                            format!(
                                "Saved {}",
                                p.file_name().unwrap_or_default().to_string_lossy()
                            )
                        }),
                        MediaJob::Command(Command::Import { path }) => {
                            library.import(&path).map(|added| {
                                if added {
                                    "Import complete".into()
                                } else {
                                    "Already in the library".into()
                                }
                            })
                        }
                        MediaJob::Command(Command::Export { id, path }) => library
                            .export(&id, &path)
                            .map(|_| "Original file exported".into()),
                        MediaJob::Command(Command::Trash { id }) => {
                            library.trash(&id).map(|_| "Moved to Trash".into())
                        }
                        MediaJob::Command(Command::Purge { id }) => {
                            library.purge(&id).map(|_| "Deleted from Trash".into())
                        }
                        MediaJob::Command(Command::Restore { id }) => {
                            library.restore(&id).map(|_| "Clip restored".into())
                        }
                        _ => unreachable!(),
                    };
                    rev.fetch_add(1, Ordering::Release);
                    n.fetch_sub(1, Ordering::Release);
                    let text = result.unwrap_or_else(|e| format!("Library error: {e}"));
                    let _ = events.try_send(Event::Notice(text));
                }
            })?;
        Ok(Self {
            tx,
            count,
            revision,
            rescan,
            thread,
        })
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

    pub(crate) fn finish(self) {
        drop(self.tx);
        let _ = self.thread.join();
    }
    pub(crate) fn flush(&self) -> Result<()> {
        let (done, drained) = mpsc::channel();
        self.tx
            .send(MediaJob::Flush(done))
            .map_err(|_| anyhow::anyhow!("Library worker stopped"))?;
        drained.recv()?;
        Ok(())
    }
}

pub(crate) fn library_reader(reader: Library) -> Result<SyncSender<(Command, Reply)>> {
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
                        Command::Detail { id } => serde_json::to_value(reader.detail(&id)?),
                        Command::List {
                            trashed,
                            offset,
                            limit,
                        } if (1..=64).contains(&limit) => {
                            serde_json::to_value(reader.list(trashed, offset, limit)?)
                        }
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
                            oldest_first,
                        } => serde_json::to_value(reader.browse(
                            trashed,
                            offset,
                            limit,
                            &query,
                            (&kind, &game),
                            oldest_first,
                        )?),
                        _ => return Err("Invalid library query".into()),
                    }
                    .map_err(|e| e.to_string())
                })();
                let _ = reply.send(result);
            }
        })?;
    Ok(tx)
}
