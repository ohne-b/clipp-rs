//! Keep the desktop's grant and restricted PipeWire connection together.
//! A retry with a different encoder must never create a second grant.
use crate::linux::{display, portal_runtime};
use anyhow::{Context, Result, bail, ensure};
use ashpd::desktop::{
    PersistMode, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use futures_util::StreamExt;
use std::{os::fd::OwnedFd, sync::Arc, time::Duration};
use tokio::time::timeout;

const CLOSED: &str = "The desktop stopped sharing";

fn cursor_mode(modes: CursorMode, show: bool) -> Result<CursorMode> {
    if show && modes.contains(CursorMode::EMBEDDED) {
        return Ok(CursorMode::EMBEDDED);
    }
    // The encoder reads pixels only. Separate cursor metadata leaves
    // those pixels untouched on desktops without a hidden mode.
    if modes.contains(CursorMode::HIDDEN) {
        return Ok(CursorMode::HIDDEN);
    }
    if modes.contains(CursorMode::METADATA) {
        return Ok(CursorMode::METADATA);
    }
    if modes.contains(CursorMode::EMBEDDED) {
        bail!("The desktop cannot hide the cursor. Enable Record mouse cursor to continue")
    }
    bail!("The desktop did not offer a supported cursor mode")
}

struct Grant {
    session: Arc<Session<Screencast>>,
    watch: tokio::task::JoinHandle<()>,
}

impl Grant {
    async fn new(portal: &Screencast) -> Result<Self> {
        let session = Arc::new(portal.create_session(Default::default()).await?);
        let listener = session.clone();
        let (ready, registered) = tokio::sync::oneshot::channel();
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
        });
        // Even a timeout while subscribing must close the new session.
        let grant = Self { session, watch };
        registered.await??;
        Ok(grant)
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
        ensure!(!self.grant.watch.is_finished(), CLOSED);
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
        let mut grant = Grant::new(&portal).await?;
        // The portal may revoke sharing while a request is still pending.
        let (remote, target) = tokio::select! {
            biased;
            _ = &mut grant.watch => bail!(CLOSED),
            result = Self::select(&portal, &grant.session, kind, cursor) => result?,
        };
        Ok(Self {
            remote,
            target,
            grant,
        })
    }

    async fn select(
        portal: &Screencast,
        session: &Session<Screencast>,
        kind: SourceType,
        cursor: bool,
    ) -> Result<(OwnedFd, Target)> {
        let mut options = SelectSourcesOptions::default()
            .set_sources(kind)
            .set_multiple(false);
        if portal.version() >= 2 {
            let modes = portal.available_cursor_modes().await?;
            options = options.set_cursor_mode(cursor_mode(modes, cursor)?);
        }
        // A newly opened window can only be identified heuristically by
        // some compositors. Restore displays only, never guess a window.
        let root = crate::storage::data_root()?;
        let persist = kind == SourceType::MONITOR && portal.version() >= 4;
        if persist {
            let saved = display::read(&root);
            options = options
                .set_persist_mode(PersistMode::ExplicitlyRevoked)
                .set_restore_token(saved.as_deref());
        }
        portal.select_sources(session, options).await?.response()?;
        let response = portal
            .start(session, None, Default::default())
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
        if persist {
            display::save(&root, response.restore_token())?;
        }
        let remote = portal
            .open_pipe_wire_remote(session, Default::default())
            .await?;
        Ok((remote, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_requests_never_expose_a_hidden_pointer_or_send_unknown_flags() {
        let hidden = CursorMode::HIDDEN;
        let embedded = CursorMode::EMBEDDED;
        let metadata = CursorMode::METADATA;
        for show in [false, true] {
            assert!(cursor_mode(CursorMode::empty(), show).is_err());
            assert_eq!(cursor_mode(metadata, show).unwrap(), metadata);
            assert_eq!(cursor_mode(hidden | metadata, show).unwrap(), hidden);
        }
        assert!(cursor_mode(embedded, false).is_err());
        assert_eq!(cursor_mode(embedded | metadata, false).unwrap(), metadata);
        assert_eq!(cursor_mode(embedded | hidden, true).unwrap(), embedded);
    }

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
