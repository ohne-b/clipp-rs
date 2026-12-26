use super::{
    scope,
    security::{Descriptor, sid},
};
use crate::VERSION;
use anyhow::{Context, Result, ensure};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::Duration,
};
use tokio::{
    net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer},
    time::timeout,
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::SECURITY_IDENTIFICATION,
    System::{Pipes::GetNamedPipeServerProcessId, Threading::*},
};

pub fn current_user_sid() -> Result<String> {
    sid(unsafe { GetCurrentProcess() })
}

fn endpoint(me: &str) -> Result<String> {
    Ok(format!(r"\\.\pipe\ClippRS-v{VERSION}-{}-{}", me, scope()?))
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

pub(super) async fn open() -> Result<NamedPipeClient> {
    let me = current_user_sid()?;
    let pipe = connect(&endpoint(&me)?).await?;
    verify_pipe_server(&pipe, &me)?;
    Ok(pipe)
}
pub(super) struct Listener {
    name: String,
    descriptor: Descriptor,
    pipe: NamedPipeServer,
}
impl Listener {
    pub fn bind() -> Result<Self> {
        let me = current_user_sid()?;
        let name = endpoint(&me)?;
        let descriptor = Descriptor::new(&me)?;
        let pipe = descriptor.listen(&name, true)?;
        Ok(Self {
            name,
            descriptor,
            pipe,
        })
    }
    pub async fn accept(&mut self) -> Result<NamedPipeServer> {
        self.pipe.connect().await?;
        Ok(std::mem::replace(
            &mut self.pipe,
            self.descriptor.listen(&self.name, false)?,
        ))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use tokio::runtime::Builder;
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
