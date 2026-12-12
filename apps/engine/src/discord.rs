use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{thread, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    sync::watch,
    time::{Instant, sleep, sleep_until, timeout},
};
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;

const APP_ID: &str = "1581331849207353538";
const IO_LIMIT: Duration = Duration::from_secs(2);
type Activity = Option<&'static str>;

pub(crate) struct Presence {
    state: watch::Sender<Activity>,
    done: std::sync::mpsc::Receiver<()>,
}

impl Presence {
    pub fn start() -> Option<Self> {
        // Disposable libraries must never publish to the user's Discord account.
        if clipp_protocol::scope().ok()?.as_str() != "app" {
            return None;
        }
        let (state, changes) = watch::channel(None);
        let (finished, done) = std::sync::mpsc::channel::<()>();
        thread::Builder::new()
            .name("discord".into())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(run(changes));
                }
                let _ = finished.send(());
            })
            .ok()?;
        Some(Self { state, done })
    }

    pub fn shutdown(self) {
        self.state.send_replace(None);
        drop(self.state);
        let _ = self.done.recv_timeout(Duration::from_millis(150));
    }

    pub fn update(&self, enabled: bool, active: bool) {
        let next = activity(enabled, active);
        self.state.send_if_modified(|old| {
            let changed = *old != next;
            *old = next;
            changed
        });
    }
}

async fn run(mut changes: watch::Receiver<Activity>) {
    let mut delay = 1;
    while changes.wait_for(Option::is_some).await.is_ok() {
        if let Ok(pipe) = connect()
            && session(pipe, &mut changes, &mut delay).await.is_ok()
        {
            delay = 1;
            continue;
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(delay)) => delay = (delay * 2).min(60),
            _ = changes.changed() => delay = 1,
        }
    }
}

fn activity(enabled: bool, active: bool) -> Activity {
    enabled.then_some(if active {
        "Recording with clipp-rs"
    } else {
        "Using clipp-rs"
    })
}

fn connect() -> Result<NamedPipeClient> {
    let me = clipp_protocol::current_user_sid()?;
    let mut options = ClientOptions::new();
    options.security_qos_flags(SECURITY_IDENTIFICATION);
    for index in 0..10 {
        if let Ok(pipe) = options.open(format!(r"\\.\pipe\discord-ipc-{index}"))
            && clipp_protocol::verify_pipe_server(&pipe, &me).is_ok()
        {
            return Ok(pipe);
        }
    }
    bail!("Discord unavailable")
}

async fn send(out: &mut (impl AsyncWrite + Unpin), opcode: u32, body: &Value) -> Result<()> {
    let bytes = serde_json::to_vec(body)?;
    let mut frame = Vec::with_capacity(8 + bytes.len());
    frame.extend(opcode.to_le_bytes());
    frame.extend((bytes.len() as u32).to_le_bytes());
    frame.extend(bytes);
    timeout(IO_LIMIT, out.write_all(&frame)).await??;
    Ok(())
}

async fn receive(input: &mut (impl AsyncRead + Unpin)) -> Result<(u32, Value)> {
    let op = input.read_u32_le().await?;
    let len = input.read_u32_le().await?;
    ensure!(len <= 64 * 1024, "Oversized Discord frame");
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes).await?;
    Ok((op, serde_json::from_slice(&bytes)?))
}

fn command(activity: Activity, nonce: u64) -> Value {
    let activity = activity.map(|details| {
        json!({
            "details": details,
            "assets": {"large_image":"clipp_rs", "large_text":"clipp-rs"},
            "buttons": [{"label":"Download","url":"https://github.com/ohne-b/clipp-rs/releases"}]
        })
    });
    json!({"cmd":"SET_ACTIVITY", "args":{"pid":std::process::id(),"activity":activity}, "nonce":nonce.to_string()})
}

async fn session(
    pipe: impl AsyncRead + AsyncWrite + Unpin,
    changes: &mut watch::Receiver<Activity>,
    delay: &mut u64,
) -> Result<()> {
    let (mut input, mut out) = tokio::io::split(pipe);
    send(&mut out, 0, &json!({"v":1,"client_id":APP_ID})).await?;
    let (op, ready) = timeout(IO_LIMIT, receive(&mut input)).await??;
    ensure!(
        op == 1 && ready["evt"] == "READY",
        "Discord handshake failed"
    );
    let mut nonce = 0;
    let mut sent = None;
    let mut due = Instant::now();
    loop {
        // Keep partial frames across changes to the recorder state.
        let frame = receive(&mut input);
        tokio::pin!(frame);
        loop {
            let next = *changes.borrow_and_update();
            if next.is_none() {
                send(&mut out, 1, &command(None, nonce + 1)).await?;
                return Ok(());
            }
            tokio::select! {
                result = &mut frame => {
                    let (op, body) = result?;
                    match op {
                        1 if body["evt"] == "ERROR" => bail!("Activity rejected"),
                        1 if body["cmd"] == "SET_ACTIVITY" => *delay = 1,
                        1 | 4 => (),
                        3 => send(&mut out, 4, &body).await?,
                        _ => bail!("Discord disconnected"),
                    }
                    break;
                }
                _ = sleep_until(due), if sent != next => {
                    nonce += 1;
                    send(&mut out, 1, &command(next, nonce)).await?;
                    sent = next;
                    due = Instant::now() + Duration::from_secs(5);
                }
                result = changes.changed() => { result?; }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handshake_activity_ping_disconnect_and_clear() {
        let (state, mut changes) = watch::channel(activity(true, false));
        let mut delay = 1;
        for active in [false, true] {
            state.send_replace(activity(true, active));
            let (client, mut discord) = tokio::io::duplex(4096);
            let peer = async {
                assert_eq!(
                    receive(&mut discord).await.unwrap(),
                    (0, json!({"v":1,"client_id":"1581331849207353538"}))
                );
                send(&mut discord, 1, &json!({"evt":"READY"}))
                    .await
                    .unwrap();
                let (op, body) = receive(&mut discord).await.unwrap();
                assert_eq!(op, 1);
                assert_eq!(body["cmd"], "SET_ACTIVITY");
                let info = &body["args"]["activity"];
                assert_eq!(
                    info["details"],
                    if active {
                        "Recording with clipp-rs"
                    } else {
                        "Using clipp-rs"
                    }
                );
                assert_eq!(info["assets"]["large_image"], "clipp_rs");
                assert_eq!(
                    info["buttons"],
                    json!([{"label":"Download","url":"https://github.com/ohne-b/clipp-rs/releases"}])
                );
                send(&mut discord, 3, &json!({"ping":1})).await.unwrap();
                assert_eq!(receive(&mut discord).await.unwrap(), (4, json!({"ping":1})));
                if active {
                    state.send_replace(activity(false, true));
                    let (_, clear) = receive(&mut discord).await.unwrap();
                    assert_eq!(clear["args"].get("activity"), Some(&Value::Null));
                }
                drop(discord);
            };
            let (result, ()) = timeout(IO_LIMIT, async {
                tokio::join!(session(client, &mut changes, &mut delay), peer)
            })
            .await
            .unwrap();
            assert_eq!(result.is_ok(), active);
        }
    }
}
