mod catalog;

use crate::capture::games::GameKey;
use anyhow::{Result, bail, ensure};
use catalog::{Cache, Catalog, Game};
use serde_json::{Value, json};
use std::{
    path::Path,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
#[cfg(windows)]
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::watch,
    time::{Instant, sleep, sleep_until, timeout},
};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;

const APP_ID: &str = "1581331849207353538";
const IO_LIMIT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
struct CaptureState {
    active: bool,
    recording: bool,
    game: Option<GameKey>,
    started_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Activity {
    active: bool,
    recording: bool,
    game: Option<Game>,
    started_ms: u64,
}

type State = Option<CaptureState>;

pub(crate) struct Presence {
    state: watch::Sender<State>,
    done: std::sync::mpsc::Receiver<()>,
}

impl Presence {
    pub fn start(root: &Path) -> Option<Self> {
        // Disposable libraries must never publish to the user's Discord account.
        if clipp_protocol::scope().ok()?.as_str() != "app" {
            return None;
        }
        let root = root.to_owned();
        let (state, changes) = watch::channel(None);
        let (finished, done) = std::sync::mpsc::channel::<()>();
        thread::Builder::new()
            .name("discord".into())
            .spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(run(changes, &root));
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

    pub fn update(
        &self,
        settings: &clipp_protocol::Settings,
        active: bool,
        recording: bool,
        game: Option<&GameKey>,
    ) {
        self.state.send_if_modified(|old| {
            let next = capture_state(settings, active, recording, game, old.as_ref());
            if *old == next {
                return false;
            }
            *old = next;
            true
        });
    }
}

async fn run(mut changes: watch::Receiver<State>, root: &Path) {
    let mut cache = Cache::new(root);
    let mut delay = 1;
    while changes.wait_for(Option::is_some).await.is_ok() {
        if let Ok(Ok(pipe)) = timeout(IO_LIMIT, connect()).await {
            let result = session(pipe, &mut changes, &mut delay, &mut cache).await;
            cache.cancel();
            if result.is_ok() {
                delay = 1;
                continue;
            }
        }
        tokio::select! {
            _ = sleep(Duration::from_secs(delay)) => delay = (delay * 2).min(60),
            _ = changes.changed() => delay = 1,
        }
    }
}

fn capture_state(
    settings: &clipp_protocol::Settings,
    active: bool,
    recording: bool,
    game: Option<&GameKey>,
    previous: Option<&CaptureState>,
) -> State {
    if !settings.discord_presence.unwrap_or(true) {
        return None;
    }
    let game = game.filter(|_| active && settings.discord_game.unwrap_or(true));
    // Keep game time across mode changes, catalog refreshes and RPC reconnects.
    let started_ms = match (game, previous) {
        (None, _) => 0,
        (Some(key), Some(old)) if old.game.as_ref() == Some(key) => old.started_ms,
        _ => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
    };
    Some(CaptureState {
        active,
        recording,
        game: game.cloned(),
        started_ms,
    })
}

impl CaptureState {
    fn resolve(&self, catalog: &Catalog) -> Activity {
        let game = self
            .game
            .as_ref()
            .and_then(|key| catalog.lookup(key))
            .cloned();
        Activity {
            active: self.active,
            recording: self.recording && game.is_some(),
            started_ms: if game.is_some() { self.started_ms } else { 0 },
            game,
        }
    }
}

#[cfg(target_os = "linux")]
async fn connect() -> Result<tokio::net::UnixStream> {
    let base = clipp_protocol::runtime_dir()?;
    let root = base.parent().unwrap();
    for dir in [root.to_owned(), root.join("app/com.discordapp.Discord")] {
        for index in 0..10 {
            if let Ok(stream) =
                tokio::net::UnixStream::connect(dir.join(format!("discord-ipc-{index}"))).await
                && stream.peer_cred()?.uid() == rustix::process::geteuid().as_raw()
            {
                return Ok(stream);
            }
        }
    }
    bail!("Discord unavailable")
}

#[cfg(windows)]
async fn connect() -> Result<NamedPipeClient> {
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

fn command(activity: Option<&Activity>, nonce: u64) -> Value {
    let activity = activity.map(|state| {
        let mut payload = json!({
            "type": 0,
            "status_display_type": 0,
            "details": if state.active { "Recording with clipp-rs" } else { "Using clipp-rs" },
            "assets": {"large_image":"clipp_rs", "large_text":"clipp-rs"},
            "buttons": [{"label":"Free Download","url":"https://ohne-b.github.io/clipp-rs/"}]
        });
        if let Some(game) = &state.game {
            let verb = if state.recording {
                "Recording"
            } else {
                "Clipping"
            };
            payload["name"] = format!("{} with clipp-rs", game.name).into();
            payload["timestamps"] = json!({"start":state.started_ms});
            payload["details"] = format!("{verb} {}", game.name).into();
            if let Some(url) = &game.image {
                payload["assets"] = json!({
                    "large_image":url, "large_text":game.name,
                    "small_image":"clipp_rs", "small_text":"clipp-rs"
                });
            }
        }
        payload
    });
    json!({"cmd":"SET_ACTIVITY", "args":{"pid":std::process::id(),"activity":activity}, "nonce":nonce.to_string()})
}

async fn session(
    pipe: impl AsyncRead + AsyncWrite + Unpin,
    changes: &mut watch::Receiver<State>,
    delay: &mut u64,
    cache: &mut Cache,
) -> Result<()> {
    let (mut input, mut out) = tokio::io::split(pipe);
    send(&mut out, 0, &json!({"v":1,"client_id":APP_ID})).await?;
    let (op, ready) = timeout(IO_LIMIT, receive(&mut input)).await??;
    ensure!(
        op == 1 && ready["evt"] == "READY",
        "Discord handshake failed"
    );
    let mut nonce = 0;
    let mut sent: Option<Activity> = None;
    let mut rejected_image = None;
    let mut rejected_name = None;
    let mut due = Instant::now();
    loop {
        // Keep partial frames across changes to the recorder state.
        let frame = receive(&mut input);
        tokio::pin!(frame);
        loop {
            let Some(state) = changes.borrow_and_update().clone() else {
                send(&mut out, 1, &command(None, nonce + 1)).await?;
                return Ok(());
            };
            if state.game.is_none() {
                cache.cancel();
            }
            let mut next = state.resolve(&cache.catalog);
            // If Discord rejects external artwork, retry with our registered asset.
            if let Some(game) = &mut next.game {
                if rejected_name.as_ref() == Some(&game.name) {
                    next.game = None;
                    next.recording = false;
                    next.started_ms = 0;
                } else if rejected_image.as_ref() == Some(&game.name) {
                    game.image = None;
                }
            }
            if next.game.is_none() && sent.as_ref().is_some_and(|s| s.game.is_some()) {
                due = Instant::now();
            }
            tokio::select! {
                _ = cache.refresh(), if state.game.is_some() => {}
                result = &mut frame => {
                    let (op, body) = result?;
                    match op {
                        1 if body["evt"] == "ERROR" => {
                            if body["nonce"].as_str().is_some_and(|n| n.parse::<u64>().ok() != Some(nonce)) {
                                break;
                            }
                            let Some(game) = sent.as_ref().and_then(|s| s.game.as_ref()) else {
                                bail!("Activity rejected");
                            };
                            if game.image.is_some() {
                                rejected_image = Some(game.name.clone());
                            } else {
                                rejected_name = Some(game.name.clone());
                            }
                            due = Instant::now();
                        }
                        1 if body["cmd"] == "SET_ACTIVITY" => *delay = 1,
                        1 | 4 => (),
                        3 => send(&mut out, 4, &body).await?,
                        _ => bail!("Discord disconnected"),
                    }
                    break;
                }
                _ = sleep_until(due), if sent.as_ref() != Some(&next) => {
                    nonce += 1;
                    send(&mut out, 1, &command(Some(&next), nonce)).await?;
                    sent = Some(next);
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
    use clipp_protocol::Settings;

    fn game_key() -> GameKey {
        GameKey {
            store: None,
            executable: "pilot.exe".into(),
        }
    }

    #[test]
    fn both_switches_default_on_but_only_active_capture_can_identify_a_game() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        let key = game_key();
        let state =
            |settings: &Settings, active| capture_state(settings, active, false, Some(&key), None);
        assert_eq!(state(&settings, true).unwrap().game.as_ref(), Some(&key));
        assert!(state(&settings, false).unwrap().game.is_none());
        settings.discord_game = Some(false);
        assert!(state(&settings, true).unwrap().game.is_none());
        settings.discord_presence = Some(false);
        settings.discord_game = Some(true);
        assert!(state(&settings, true).is_none());
    }

    #[test]
    fn game_timer_tracks_the_shared_game_and_clears_on_idle() {
        let settings = Settings::default();
        let key = game_key();
        let mut old = capture_state(&settings, true, false, Some(&key), None).unwrap();
        old.started_ms = 1234;
        let update = |game| capture_state(&settings, true, true, game, Some(&old)).unwrap();
        assert_eq!(update(Some(&key)).started_ms, 1234);
        let other = GameKey {
            executable: "other.exe".into(),
            store: None,
        };
        assert!(update(Some(&other)).started_ms > 1234);
        assert_eq!(update(None).started_ms, 0);
        let idle = capture_state(&settings, false, false, None, Some(&old)).unwrap();
        let body = command(Some(&idle.resolve(&Catalog::default())), 1);
        let info = &body["args"]["activity"];
        assert_eq!(info["details"], "Using clipp-rs");
        assert_eq!(info["assets"]["large_image"], "clipp_rs");
        assert!(info.get("timestamps").is_none());
        assert!(info.get("name").is_none());
    }

    #[tokio::test]
    async fn game_artwork_rejection_and_switches_update_the_same_connection() {
        let root = tempfile::tempdir().unwrap();
        let mut cache = Cache::new(root.path());
        std::fs::write(
            root.path().join("discord-games-v1.json"),
            br#"[{
            "id":"123","name":"Sky Pilot","icon_hash":"0123456789abcdef0123456789abcdef",
            "executables":[{"os":"win32","name":"Pilot.exe"}]
        }]"#,
        )
        .unwrap();
        cache.refresh().await;
        let mut settings = Settings::default();
        let key = game_key();
        let state = capture_state(&settings, true, false, Some(&key), None).unwrap();
        let started = state.started_ms;
        assert!(started > 1_000_000_000_000);
        let mut recording = state.clone();
        recording.recording = true;
        let payload = command(Some(&recording.resolve(&cache.catalog)), 1);
        assert_eq!(
            payload["args"]["activity"]["details"],
            "Recording Sky Pilot"
        );
        let (sender, mut changes) = watch::channel(Some(state));
        let (client, mut discord) = tokio::io::duplex(4096);
        let mut delay = 1;
        let peer = async {
            let (_, hello) = receive(&mut discord).await.unwrap();
            assert_eq!(hello["client_id"], APP_ID);
            send(&mut discord, 1, &json!({"evt":"READY"}))
                .await
                .unwrap();
            let (_, body) = receive(&mut discord).await.unwrap();
            let info = &body["args"]["activity"];
            assert_eq!(info["name"], "Sky Pilot with clipp-rs");
            assert_eq!(info["type"], 0);
            assert_eq!(info["status_display_type"], 0);
            assert_eq!(info["timestamps"]["start"], started);
            assert_eq!(info["details"], "Clipping Sky Pilot");
            assert_eq!(
                info["assets"]["large_image"],
                "https://cdn.discordapp.com/app-icons/123/0123456789abcdef0123456789abcdef.png?size=512"
            );
            assert_eq!(info["assets"]["small_image"], "clipp_rs");
            assert!(!body.to_string().contains("pilot.exe"));
            send(
                &mut discord,
                1,
                &json!({"evt":"ERROR","nonce":body["nonce"]}),
            )
            .await
            .unwrap();
            let (_, retry) = receive(&mut discord).await.unwrap();
            assert_eq!(retry["args"]["activity"]["name"], "Sky Pilot with clipp-rs");
            assert_eq!(retry["args"]["activity"]["timestamps"]["start"], started);
            assert_eq!(
                retry["args"]["activity"]["assets"]["large_image"],
                "clipp_rs"
            );
            settings.discord_game = Some(false);
            sender.send_replace(capture_state(&settings, true, false, Some(&key), None));
            let (_, generic) = receive(&mut discord).await.unwrap();
            assert!(generic["args"]["activity"].get("timestamps").is_none());
            assert_eq!(
                generic["args"]["activity"]["details"],
                "Recording with clipp-rs"
            );
            assert!(!generic.to_string().contains("Sky Pilot"));
            settings.discord_presence = Some(false);
            sender.send_replace(capture_state(&settings, true, false, Some(&key), None));
            let (_, clear) = receive(&mut discord).await.unwrap();
            assert_eq!(clear["args"].get("activity"), Some(&Value::Null));
        };
        let (result, ()) = timeout(IO_LIMIT, async {
            tokio::join!(session(client, &mut changes, &mut delay, &mut cache), peer)
        })
        .await
        .unwrap();
        result.unwrap();
    }

    #[tokio::test]
    async fn handshake_activity_ping_disconnect_and_clear() {
        let mut cache = Cache::new(Path::new("."));
        let (state, mut changes) = watch::channel(None);
        let mut delay = 1;
        for active in [false, true] {
            state.send_replace(capture_state(
                &Default::default(),
                active,
                false,
                None,
                None,
            ));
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
                    json!([{"label":"Free Download","url":"https://ohne-b.github.io/clipp-rs/"}])
                );
                send(&mut discord, 3, &json!({"ping":1})).await.unwrap();
                assert_eq!(receive(&mut discord).await.unwrap(), (4, json!({"ping":1})));
                if active {
                    state.send_replace(None);
                    let (_, clear) = receive(&mut discord).await.unwrap();
                    assert_eq!(clear["args"].get("activity"), Some(&Value::Null));
                }
                drop(discord);
            };
            let (result, ()) = timeout(IO_LIMIT, async {
                tokio::join!(session(client, &mut changes, &mut delay, &mut cache), peer)
            })
            .await
            .unwrap();
            assert_eq!(result.is_ok(), active);
        }
    }
}
