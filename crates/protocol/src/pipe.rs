mod frame;
#[cfg(windows)]
mod security;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as transport;
#[cfg(windows)]
pub use windows::{current_user_sid, verify_pipe_server};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as transport;

use crate::Command;
use anyhow::{Context, Result, bail, ensure};
use frame::{read, write};
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::{
    runtime::Builder,
    sync::{Semaphore, oneshot},
    time::timeout,
};
pub fn scope() -> Result<String> {
    let s = std::env::var("CLIPP_SCOPE").unwrap_or_else(|_| "app".into());
    ensure!(
        !s.is_empty() && s.len() <= 40 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "Invalid CLIPP_SCOPE"
    );
    Ok(s)
}
fn deadline(cmd: &Command) -> Duration {
    match cmd {
        Command::Configure { .. } | Command::StartSession | Command::StopSession => {
            Duration::from_secs(60)
        }
        _ => Duration::from_secs(8),
    }
}
pub fn request(cmd: &Command) -> Result<Value> {
    let rt = Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        let mut pipe = transport::open().await?;
        timeout(deadline(cmd) + Duration::from_secs(1), async {
            write(&mut pipe, cmd).await?;
            match read::<Result<Value, String>>(&mut pipe).await? {
                Ok(v) => Ok(v),
                Err(e) => bail!("{e}"),
            }
        })
        .await
        .context("Engine request timed out")?
    })
}

pub type Response = oneshot::Sender<Result<Value, String>>;
// One request per connection. Each slow or disconnected peer has a fixed deadline.
pub fn serve(dispatch: impl Fn(Command, Response) + Send + Sync + 'static) -> Result<()> {
    let rt = Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        let mut listener = transport::Listener::bind()?;
        let slots = Arc::new(Semaphore::new(8));
        let dispatch = Arc::new(dispatch);
        loop {
            let mut peer = listener.accept().await?;
            let Ok(permit) = slots.clone().try_acquire_owned() else {
                continue;
            };
            let dispatch = dispatch.clone();
            tokio::spawn(async move {
                let _permit = permit;
                let result = match timeout(Duration::from_secs(3), read::<Command>(&mut peer)).await
                {
                    Ok(Ok(cmd)) => {
                        let limit = deadline(&cmd);
                        let (tx, rx) = oneshot::channel();
                        dispatch(cmd, tx);
                        match timeout(limit, rx).await {
                            Ok(Ok(response)) => response,
                            Ok(Err(_)) => Err("Engine is stopping".into()),
                            Err(_) => {
                                Err("Engine command timed out; check status before retrying".into())
                            }
                        }
                    }
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => return,
                };
                let _ = timeout(Duration::from_secs(3), write(&mut peer, result)).await;
            });
        }
    })
}

#[cfg(target_os = "linux")]
pub use linux::runtime_dir;
