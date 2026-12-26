//! Keep the desktop's grant and restricted PipeWire connection together.
//! A retry with a different encoder must never create a second grant.
use super::frame::Frame;
use crate::linux::portal_runtime;
use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::{
    PersistMode, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use futures_util::StreamExt;
use gst::prelude::*;
use std::{
    fs,
    io::Write,
    os::fd::{AsRawFd, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::timeout;

struct Grant {
    session: Arc<Session<Screencast>>,
    closed: Arc<AtomicBool>,
    watch: tokio::task::JoinHandle<()>,
}

impl Grant {
    async fn new(portal: &Screencast) -> Result<Self> {
        let session = Arc::new(portal.create_session(Default::default()).await?);
        let listener = session.clone();
        let (ready, registered) = tokio::sync::oneshot::channel();
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        let watch = tokio::spawn(async move {
            match listener.receive_closed().await {
                Ok(mut signals) => {
                    let _ = ready.send(Ok(()));
                    signals.next().await;
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
            flag.store(true, Ordering::Release);
        });
        registered.await??;
        Ok(Self {
            session,
            closed,
            watch,
        })
    }
}

impl Drop for Grant {
    fn drop(&mut self) {
        self.watch.abort();
        let session = self.session.clone();
        if let Ok(runtime) = portal_runtime() {
            runtime.spawn(async move {
                let _ = session.close().await;
            });
        }
    }
}

pub(super) struct Portal {
    pipeline: gst::Pipeline,
    sink: gst_app::AppSink,
    _remote: OwnedFd,
    grant: Grant,
}

impl Portal {
    pub fn open(window: bool, cursor: bool) -> Result<Self> {
        gst::init()?;
        portal_runtime()?.block_on(async {
            timeout(Duration::from_secs(35), Self::request(window, cursor))
                .await
                .context("Screen sharing timed out")?
        })
    }

    async fn request(window: bool, cursor: bool) -> Result<Self> {
        let portal = Screencast::new()
            .await
            .context("Open the desktop ScreenCast portal")?;
        let kind = if window {
            SourceType::WINDOW
        } else {
            SourceType::MONITOR
        };
        ensure!(
            portal.available_source_types().await?.contains(kind),
            "The desktop cannot share that source type"
        );
        let grant = Grant::new(&portal).await?;
        let mut options = SelectSourcesOptions::default()
            .set_sources(kind)
            .set_multiple(false);
        if portal.version() >= 2 {
            let modes = portal.available_cursor_modes().await?;
            let mode = if cursor && modes.contains(CursorMode::EMBEDDED) {
                CursorMode::EMBEDDED
            } else {
                CursorMode::HIDDEN
            };
            options = options.set_cursor_mode(mode);
        }
        // A newly opened window can only be identified heuristically by
        // some compositors. Restore displays only, never guess a window.
        let token = crate::storage::data_root()?.join("display-token");
        if !window && portal.version() >= 4 {
            let saved = fs::read_to_string(&token).ok();
            options = options
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(saved.as_deref());
        }
        portal
            .select_sources(&grant.session, options)
            .await?
            .response()?;
        let response = portal
            .start(&grant.session, None, Default::default())
            .await?
            .response()?;
        let [stream] = response.streams() else {
            bail!("Choose one recording source")
        };
        ensure!(
            stream.source_type().is_none_or(|t| t == kind),
            "The desktop returned a different source type"
        );
        if !window {
            if let Some(value) = response.restore_token() {
                let mut file = tempfile::NamedTempFile::new_in(token.parent().unwrap())?;
                file.write_all(value.as_bytes())?;
                file.persist(&token)?;
            } else if token.exists() {
                fs::remove_file(token)?;
            }
        }
        let remote = portal
            .open_pipe_wire_remote(&grant.session, Default::default())
            .await?;
        let source = gst::ElementFactory::make("pipewiresrc")
            .property("fd", remote.as_raw_fd())
            .build()
            .context("Install the GStreamer PipeWire plugin")?;
        // A compositor may stop producing the node without closing its
        // D-Bus session. End capture even if the last frame was stationary.
        if source.has_property("on-disconnect") {
            source.set_property_from_str("on-disconnect", "eos");
        }
        source.set_property(
            "stream-properties",
            gst::Structure::builder("props")
                .field("node.dont-reconnect", true)
                .build(),
        );
        if let Some(serial) = stream.pipewire_serial()
            && source.has_property("target-object")
        {
            source.set_property("target-object", serial.to_string());
        } else {
            source.set_property("path", stream.pipe_wire_node_id().to_string());
        }
        let convert = gst::ElementFactory::make("videoconvert").build()?;
        let sink = gst_app::AppSink::builder()
            .caps(
                &gst::Caps::builder("video/x-raw")
                    .field("format", "BGRx")
                    .build(),
            )
            .max_buffers(1)
            .drop(true)
            .sync(false)
            .build();
        let pipeline = gst::Pipeline::new();
        let elements = [&source, &convert, sink.upcast_ref()];
        pipeline.add_many(elements)?;
        gst::Element::link_many(elements)?;
        let result = Self {
            pipeline,
            sink,
            grant,
            _remote: remote,
        };
        result.pipeline.set_state(gst::State::Playing)?;
        Ok(result)
    }

    pub fn next(&self, first: bool) -> Result<Option<Frame>> {
        ensure!(
            !self.grant.closed.load(Ordering::Acquire),
            "The desktop stopped sharing"
        );
        let wait = if first {
            gst::ClockTime::from_seconds(5)
        } else {
            gst::ClockTime::ZERO
        };
        let sample = self.sink.try_pull_sample(wait);
        if let Some(bus) = self.pipeline.bus() {
            while let Some(message) = bus.pop() {
                match message.view() {
                    gst::MessageView::Error(e) => bail!("PipeWire: {}", e.error()),
                    gst::MessageView::Eos(_) => bail!("The selected source stopped sharing"),
                    _ => {}
                }
            }
        }
        ensure!(
            !self.sink.is_eos() && !self.grant.closed.load(Ordering::Acquire),
            "Screen sharing ended"
        );
        sample.map(Frame::from_sample).transpose()
    }
}

impl Drop for Portal {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}
