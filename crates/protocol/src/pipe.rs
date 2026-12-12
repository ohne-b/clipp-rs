mod frame;
mod security;

use self::{
    frame::{read, write},
    security::{Descriptor, sid},
};
use crate::{Command, VERSION};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
    time::Duration,
};
use tokio::{
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    runtime::Builder,
    sync::{Semaphore, oneshot},
    time::timeout,
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::{Pipes::GetNamedPipeServerProcessId, Threading::*},
};

pub fn scope() -> Result<String> {
    let s = std::env::var("CLIPP_SCOPE").unwrap_or_else(|_| "app".into());
    ensure!(
        !s.is_empty() && s.len() <= 40 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "Invalid CLIPP_SCOPE"
    );
    Ok(s)
}
pub fn current_user_sid() -> Result<String> {
    sid(unsafe { GetCurrentProcess() })
}

fn endpoint(me: &str) -> Result<String> {
    Ok(format!(r"\\.\pipe\ClippRS-v{VERSION}-{}-{}", me, scope()?))
}

fn deadline(cmd: &Command) -> Duration {
    match cmd {
        Command::Configure { .. } | Command::StartSession | Command::StopSession => {
            Duration::from_secs(60)
        }
        _ => Duration::from_secs(8),
    }
}
async fn connect(name: &str) -> Result<NamedPipeClient> {
    let mut options = ClientOptions::new();
    options.security_qos_flags(SECURITY_IDENTIFICATION);
    timeout(Duration::from_secs(1), async {
        loop {
            match options.open(name) {
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                result => return result,
            }
        }
    })
    .await
    .context("Engine control pipe stayed busy")?
    .context("Connecting to engine control pipe")
}
pub fn verify_pipe_server(pipe: &NamedPipeClient, me: &str) -> Result<()> {
    unsafe {
        let mut pid = 0;
        ensure!(
            GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) != 0,
            "Cannot identify pipe server"
        );
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        ensure!(!h.is_null(), "Cannot inspect pipe server");
        let h = OwnedHandle::from_raw_handle(h);
        ensure!(
            sid(h.as_raw_handle())? == me,
            "Unexpected pipe server identity"
        );
    }
    Ok(())
}

pub fn request(cmd: &Command) -> Result<Value> {
    let rt = Builder::new_current_thread().enable_all().build()?;
    rt.block_on(async {
        let me = current_user_sid()?;
        let mut pipe = connect(&endpoint(&me)?).await?;
        verify_pipe_server(&pipe, &me)?;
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
        let me = current_user_sid()?;
        let endpoint = endpoint(&me)?;
        let descriptor = Descriptor::new(&me)?;
        let mut listener = descriptor.listen(&endpoint, true)?;
        let slots = Arc::new(Semaphore::new(8));
        let dispatch = Arc::new(dispatch);
        loop {
            listener.connect().await?;
            let mut peer = std::mem::replace(&mut listener, descriptor.listen(&endpoint, false)?);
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
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn connects_after_an_occupied_pipe_gets_a_new_listener() {
        let rt = Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let me = sid(unsafe { GetCurrentProcess() }).unwrap();
            let name = format!(r"\\.\pipe\ClippRS-busy-test-{me}-{}", std::process::id());
            let descriptor = Descriptor::new(&me).unwrap();
            let first = descriptor.listen(&name, true).unwrap();
            let _occupied = ClientOptions::new().open(&name).unwrap();
            first.connect().await.unwrap();
            let client_name = name.clone();
            let client = tokio::spawn(async move { connect(&client_name).await });
            tokio::time::sleep(Duration::from_millis(40)).await;
            let next = descriptor.listen(&name, false).unwrap();
            let _client = client.await.unwrap().unwrap();
            next.connect().await.unwrap();
        });
    }
}
