//! Keep the desktop's grant and restricted PipeWire connection together.
//! A retry with a different encoder must never create a second grant.
use crate::linux::{display, portal_runtime};
use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::{
    PersistMode, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use futures_util::StreamExt;
use std::{
    os::fd::OwnedFd,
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

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Target {
    Serial(u64),
    Node(u32),
}

impl Target {
    fn select(
        requested: SourceType,
        reported: Option<SourceType>,
        node_id: u32,
        serial: Option<u64>,
    ) -> Result<Self> {
        match reported {
            Some(kind) if kind != requested => {
                bail!("The desktop returned a different source type")
            }
            // ScreenCast versions before v3 lack source_type. A display
            // request can accept that, but window capture must be explicit.
            None if requested == SourceType::WINDOW => {
                bail!("The desktop could not confirm window-only sharing")
            }
            _ => {}
        }
        if let Some(serial) = serial {
            return Ok(Self::Serial(serial));
        }
        // The core and PW_ID_ANY are reserved. The latter can connect the
        // stream to an arbitrary available source.
        ensure!(
            !matches!(node_id, 0 | u32::MAX),
            "The desktop did not identify a PipeWire video source"
        );
        Ok(Self::Node(node_id))
    }
}

pub(super) struct Share {
    pub remote: OwnedFd,
    pub target: Target,
    grant: Grant,
}

impl Share {
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.grant.closed.load(Ordering::Acquire),
            "The desktop stopped sharing"
        );
        Ok(())
    }

    pub fn open(window: bool, cursor: bool) -> Result<Self> {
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
        let root = crate::storage::data_root()?;
        if !window && portal.version() >= 4 {
            let saved = display::read(&root);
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
        let target = Target::select(
            kind,
            stream.source_type(),
            stream.pipe_wire_node_id(),
            stream.pipewire_serial(),
        )?;
        if !window {
            display::save(&root, response.restore_token())?;
        }
        let remote = portal
            .open_pipe_wire_remote(&grant.session, Default::default())
            .await?;
        Ok(Self {
            remote,
            target,
            grant,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_grant_must_explicitly_identify_one_window() {
        let window = SourceType::WINDOW;
        let display = SourceType::MONITOR;
        for reported in [None, Some(display), Some(window | display)] {
            assert!(Target::select(window, reported, 10, Some(99)).is_err());
        }
        assert!(Target::select(display, Some(window), 10, None).is_err());
        assert_eq!(
            Target::select(window, Some(window), 10, Some(99)).unwrap(),
            Target::Serial(99)
        );
    }

    #[test]
    fn older_portals_must_supply_a_specific_display_node() {
        let display = SourceType::MONITOR;
        assert_eq!(
            Target::select(display, None, 10, None).unwrap(),
            Target::Node(10)
        );
        for reserved in [0, u32::MAX] {
            assert!(Target::select(display, None, reserved, None).is_err());
        }
    }
}
