use crate::{
    runtime::Event,
    storage::{Library, data_root},
    work::library_reader,
};
use anyhow::{Context, Result};
use clipp_protocol::Command;
use serde_json::Value;
use std::{
    ffi::OsString,
    fs,
    sync::mpsc::{SyncSender, TrySendError},
    thread,
};

pub(crate) type Reply = tokio::sync::oneshot::Sender<Result<Value, String>>;

pub(crate) fn client(args: &[OsString]) -> Result<()> {
    let input = args.get(1).context("Supply a JSON command or file")?;
    let text = if args[0] == "--command-file" {
        fs::read_to_string(input)?
    } else {
        input.to_string_lossy().into_owned()
    };
    let result = (|| -> Result<Value> {
        let cmd = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
        clipp_protocol::request(&cmd)
    })();
    let out = serde_json::to_string_pretty(&result.as_ref().map_err(ToString::to_string))?;
    if args.len() == 4 && args[2] == "--reply-file" {
        fs::write(&args[3], out)?
    } else {
        println!("{out}")
    }
    result.map(|_| ())
}

pub(crate) struct Server {
    shutdown: tokio::sync::oneshot::Sender<()>,
    worker: thread::JoinHandle<()>,
}

impl Server {
    pub fn stop(self) -> Result<()> {
        let _ = self.shutdown.send(());
        self.worker
            .join()
            .map_err(|_| anyhow::anyhow!("Recorder command server stopped unexpectedly"))
    }
}

pub(crate) fn serve(
    reader: Library,
    revision: std::sync::Arc<std::sync::atomic::AtomicU64>,
    events: SyncSender<Event>,
) -> Result<Server> {
    let queries = library_reader(reader, revision)?;
    let pipe_events = events.clone();
    let (shutdown, stop) = tokio::sync::oneshot::channel();
    let worker = thread::Builder::new().name("pipe".into()).spawn(move || {
        if let Err(e) = clipp_protocol::serve(stop, move |cmd, reply| {
            if matches!(
                cmd,
                Command::Favorite { .. }
                    | Command::List { .. }
                    | Command::Games { .. }
                    | Command::Browse { .. }
                    | Command::Detail { .. }
                    | Command::GameNames { .. }
            ) {
                if let Err(
                    TrySendError::Full((_, reply)) | TrySendError::Disconnected((_, reply)),
                ) = queries.try_send((cmd, reply))
                {
                    let _ = reply.send(Err("Library query queue is full".into()));
                }
                return;
            }
            if let Err(
                TrySendError::Full(Event::Request(_, reply))
                | TrySendError::Disconnected(Event::Request(_, reply)),
            ) = pipe_events.try_send(Event::Request(Box::new(cmd), reply))
            {
                let _ = reply.send(Err("Engine busy or shutting down".into()));
            }
        }) {
            if let Ok(path) = data_root() {
                let _ = fs::write(
                    path.join("startup-error.txt"),
                    format!("Recorder connection failed: {e:#}"),
                );
            }
            let _ = events.send(Event::Quit);
        }
    })?;
    Ok(Server { shutdown, worker })
}
