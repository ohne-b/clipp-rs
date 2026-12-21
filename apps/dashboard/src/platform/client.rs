use crate::{
    Dashboard, Shortcuts,
    app::{SCREENSHOTS, SESSIONS, TRASH},
};
use anyhow::{Context, Result, ensure};
use clipp_protocol::{Clip, Command, Sources, Status, UpdatePhase, request};
use std::os::windows::process::CommandExt;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

pub enum Job {
    Connect,
    Microphone(String),
    Settings(Box<(clipp_protocol::Settings, clipp_protocol::Settings)>),
    Favorite(String, bool),
    Preset(Command),
    SaveShortcuts(Shortcuts),
    Request(Command),
    Render(Box<clipp_protocol::ClipEdit>),
    Updater(Command),
    Sources,
    Browse(Browse),
    Detail { id: String, token: u64 },
    Stop,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Browse {
    pub view: i32,
    pub number: u32,
    pub kind_index: i32,
    pub query: String,
    pub games: Vec<String>,
    pub oldest_first: bool,
    pub largest_first: bool,
}

#[derive(Default)]
pub struct Page {
    pub number: u32,
    pub clips: Vec<Clip>,
    pub has_next: bool,
    pub games: Vec<String>,
    pub catalog: Vec<clipp_protocol::GameSummary>,
}

pub enum Update {
    TrashSettled(usize),
    Connecting,
    Render(Result<(u32, u64), String>),
    Favorite(String, Result<(), String>),
    Offline(String),
    Status(Box<Status>),
    UpdaterResult(Result<(), String>),
    PresetResult(std::path::PathBuf, bool, Result<(), String>),
    SettingsResult(Result<(), String>),
    ShortcutsResult(Result<(), String>),
    Library {
        browse: Browse,
        page: Page,
    },
    Detail {
        token: u64,
        result: Result<Clip, String>,
    },
    Sources(Sources),
    Message(String),
}

pub struct Client {
    pub jobs: SyncSender<Job>,
    pub updates: Receiver<Update>,
    pub worker: thread::JoinHandle<()>,
    pub attach: SyncSender<slint::Weak<Dashboard>>,
    pub acceleration: Option<bool>,
}

pub fn start() -> Result<Client> {
    let (choice, preference) = mpsc::sync_channel(1);
    let (attach, window) = mpsc::sync_channel::<slint::Weak<Dashboard>>(1);
    let (job_tx, jobs) = mpsc::sync_channel(16);
    let (updates, update_rx) = mpsc::sync_channel(16);
    let worker = thread::Builder::new()
        .name("dashboard-ipc".into())
        .spawn(move || {
            // Select Slint's renderer from the first recorder reply, before creating the window.
            let initial = start_engine();
            let _ = choice.send(
                initial
                    .as_ref()
                    .ok()
                    .and_then(|s| s.dashboard_hardware_acceleration),
            );
            let Ok(ui) = window.recv() else { return };
            run(jobs, initial, move |update| {
                if updates.send(update).is_ok() {
                    let _ = ui.upgrade_in_event_loop(|ui| ui.invoke_dispatch());
                }
            });
        })?;
    // A slow recorder must not block access to the offline dashboard.
    let acceleration = preference
        .recv_timeout(Duration::from_secs(2))
        .ok()
        .flatten();
    Ok(Client {
        jobs: job_tx,
        updates: update_rx,
        worker,
        attach,
        acceleration,
    })
}

// Combine only adjacent reads. Never reorder writes, recorder commands or Stop.
fn latest_browse(mut next: Browse, jobs: &Receiver<Job>, pending: &mut Option<Job>) -> Browse {
    while let Ok(job) = jobs.try_recv() {
        match job {
            Job::Browse(newer) => next = newer,
            other => {
                *pending = Some(other);
                break;
            }
        }
    }
    next
}

fn run(jobs: Receiver<Job>, initial: Result<Status>, send: impl Fn(Update)) {
    let mut initial = Some(initial);
    let mut pending = None;
    let mut revision = None;
    let mut pending_trash = 0;
    let mut connected = false;
    let mut status_before: Option<Status> = None;
    let mut browse = Browse::default();
    loop {
        let job = if pending.is_some() {
            pending.take()
        } else if connected {
            let interval = if pending_trash > 0 {
                Duration::from_millis(150)
            } else if status_before.as_ref().is_some_and(|status| {
                matches!(
                    status.render.as_ref().map(|r| &r.state),
                    Some(clipp_protocol::RenderState::Running(_))
                ) || matches!(
                    status.update.phase,
                    UpdatePhase::Checking | UpdatePhase::Downloading | UpdatePhase::Installing
                )
            }) {
                Duration::from_millis(300)
            } else {
                Duration::from_secs(2)
            };
            match jobs.recv_timeout(interval) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match jobs.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            }
        };
        let connect = matches!(job, Some(Job::Connect));
        let mut updater_result = None;
        let mut shortcuts_result = None;
        let mut preset_result = None;
        let mut settings_result = None;
        match job {
            Some(Job::Stop) => return,
            Some(Job::Connect) => send(Update::Connecting),
            Some(Job::Settings(edit)) => {
                let (before, after) = *edit;
                settings_result = Some(
                    status()
                        .and_then(|current| {
                            let mut settings = current.settings;
                            crate::features::settings::apply_edit(&mut settings, &before, after);
                            request(&Command::Configure {
                                settings: Box::new(settings),
                            })
                            .map(|_| ())
                        })
                        .map_err(|e| e.to_string()),
                );
            }
            Some(Job::Microphone(id)) => {
                if let Err(error) = status().and_then(|current| {
                    let mut settings = current.settings;
                    settings.microphone = id;
                    request(&Command::Configure {
                        settings: Box::new(settings),
                    })
                }) {
                    send(Update::Message(error.to_string()));
                }
            }
            Some(Job::SaveShortcuts(shortcuts)) => {
                shortcuts_result = Some(
                    status()
                        .and_then(|current| {
                            let mut settings = current.settings;
                            shortcuts.apply(&mut settings);
                            request(&Command::Configure {
                                settings: Box::new(settings),
                            })
                            .map(|_| ())
                        })
                        .map_err(|error| error.to_string()),
                );
            }
            Some(Job::Render(edit)) => {
                let result = request(&Command::Render { edit }).and_then(|reply| {
                    Ok((
                        reply["pid"].as_u64().context("Missing recorder PID")? as u32,
                        reply["token"].as_u64().context("Missing render token")?,
                    ))
                });
                send(Update::Render(result.map_err(|e| e.to_string())));
            }
            Some(Job::Request(command)) => {
                if matches!(command, Command::TrashBatch { .. }) {
                    pending_trash += 1;
                }
                if let Err(e) = request(&command) {
                    send(Update::Message(e.to_string()));
                }
            }
            Some(Job::Favorite(id, enabled)) => {
                let result = request(&Command::Favorite {
                    id: id.clone(),
                    enabled,
                })
                .map(|_| ())
                .map_err(|e| e.to_string());
                if result.is_err() {
                    revision = None;
                }
                send(Update::Favorite(id, result));
            }
            Some(Job::Preset(command)) => {
                let (path, removed) = match &command {
                    Command::SaveGamePreset { preset } => (preset.executable.clone(), false),
                    Command::RemoveGamePreset { executable } => (executable.clone(), true),
                    _ => unreachable!(),
                };
                preset_result = Some(Update::PresetResult(
                    path,
                    removed,
                    request(&command).map(|_| ()).map_err(|e| e.to_string()),
                ));
            }
            Some(Job::Updater(command)) => {
                updater_result = Some(
                    request(&command)
                        .map(|_| ())
                        .map_err(|error| error.to_string()),
                );
            }
            Some(Job::Sources) => match sources() {
                Ok(value) => send(Update::Sources(value)),
                Err(error) => send(Update::Message(error.to_string())),
            },
            Some(Job::Browse(next)) => {
                browse = latest_browse(next, &jobs, &mut pending);
                revision = None;
                if let Some(current) = &status_before {
                    match read_page(&browse, current.screenshot_hotkey.is_some()) {
                        Ok(page) => {
                            revision = Some((current.pid, current.library_revision));
                            let requested = browse.clone();
                            browse.number = page.number;
                            send(Update::Library {
                                browse: requested,
                                page,
                            });
                        }
                        Err(error) => {
                            send(Update::Message(format!("Could not load clips. {error}")))
                        }
                    }
                    continue;
                }
            }
            Some(Job::Detail { id, token }) => send(Update::Detail {
                token,
                result: detail(id).map_err(|error| error.to_string()),
            }),
            None => {}
        }

        let result = if connect {
            initial.take().unwrap_or_else(start_engine)
        } else {
            status()
        };
        match result {
            Ok(status) => {
                let first_connection = !connected;
                connected = true;
                if status_before
                    .as_ref()
                    .is_none_or(|old| !same_status(old, &status))
                {
                    send(Update::Status(Box::new(status.clone())));
                    status_before = Some(status.clone());
                }
                // An accepted command can still be waiting on the media worker.
                // Reconcile exactly the requests sent before this idle status.
                if pending_trash > 0 && status.jobs == 0 {
                    send(Update::TrashSettled(std::mem::take(&mut pending_trash)));
                    revision = None;
                }
                let marker = (status.pid, status.library_revision);
                if revision != Some(marker) {
                    match read_page(&browse, status.screenshot_hotkey.is_some()) {
                        Ok(page) => {
                            revision = Some(marker);
                            let requested = browse.clone();
                            browse.number = page.number;
                            send(Update::Library {
                                browse: requested,
                                page,
                            });
                        }
                        Err(error) => {
                            send(Update::Message(format!("Could not load clips. {error}")))
                        }
                    }
                }
                if first_connection {
                    match sources() {
                        Ok(value) => send(Update::Sources(value)),
                        Err(error) => send(Update::Message(format!(
                            "Could not load capture sources. {error}"
                        ))),
                    }
                }
            }
            Err(error) => {
                connected = false;
                status_before = None;
                revision = None;
                send(Update::Offline(error.to_string()));
            }
        }
        if let Some(result) = settings_result {
            send(Update::SettingsResult(result));
        }
        if let Some(result) = updater_result {
            send(Update::UpdaterResult(result));
        }
        if let Some(result) = preset_result {
            send(result);
        }
        if let Some(result) = shortcuts_result {
            send(Update::ShortcutsResult(result));
        }
    }
}

fn same_status(old: &Status, new: &Status) -> bool {
    old.pid == new.pid
        && old.settings == new.settings
        && old.game_presets == new.game_presets
        && old.capture == new.capture
        && old.last_event == new.last_event
        && old.library_revision == new.library_revision
        && old.jobs == new.jobs
        && old.render == new.render
        && old.update == new.update
}

fn status() -> Result<Status> {
    let mut status: Status = serde_json::from_value(request(&Command::Status)?)?;
    status
        .settings
        .screenshot_hotkey
        .clone_from(&status.screenshot_hotkey);
    status.settings.discord_game = status.discord_game;
    status.settings.discord_presence = status.discord_presence;
    status.settings.start_clips_muted = status.start_clips_muted;
    status.settings.playback_volume = status.playback_volume;
    status.settings.theme = status.theme;
    status.settings.trash_retention_days = status.trash_retention_days;
    status.settings.dashboard_hardware_acceleration = status.dashboard_hardware_acceleration;
    status.settings.preferences = status.preferences.take();
    status.settings.recording_options = status.recording_options;
    status.settings.encoding = status.encoding;
    Ok(status)
}

fn sources() -> Result<Sources> {
    Ok(serde_json::from_value(request(&Command::Sources)?)?)
}

fn start_engine() -> Result<Status> {
    if let Ok(status) = status() {
        return Ok(status);
    }
    ensure!(
        !clipp_protocol::installation_in_progress(),
        "clipp-rs is installing an update"
    );
    let engine = std::env::current_exe()?.with_file_name("clipp-engine.exe");
    ensure!(
        engine.is_file(),
        "clipp-engine.exe is missing from this installation"
    );
    let mut child = std::process::Command::new(engine)
        .arg("--background")
        .creation_flags(0x0800_0000)
        .spawn()
        .context("Start the recorder")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(status) = status() {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            anyhow::bail!("The recorder did not become ready");
        }
        if let Some(exit) = child.try_wait()? {
            ensure!(
                exit.success(),
                "The recorder stopped during startup ({exit})"
            );
        }
        thread::sleep(Duration::from_millis(150));
    }
}

fn detail(id: String) -> Result<Clip> {
    Ok(serde_json::from_value(request(&Command::Detail { id })?)?)
}

fn read_page(browse: &Browse, screenshot_support: bool) -> Result<Page> {
    const SIZE: u32 = 24;
    let mut number = browse.number;
    loop {
        if browse.view == crate::app::GAMES {
            let (total, catalog): (u64, Vec<clipp_protocol::GameSummary>) =
                serde_json::from_value(request(&Command::Games {
                    query: browse.query.clone(),
                    offset: number.saturating_mul(SIZE),
                    limit: SIZE,
                })?)?;
            let last = (total.saturating_sub(1) / u64::from(SIZE)) as u32;
            if number > last {
                number = last;
                continue;
            }
            return Ok(Page {
                number,
                has_next: number < last,
                catalog,
                ..Page::default()
            });
        }
        let clipp_protocol::Page {
            mut clips,
            total,
            mut games,
        } = serde_json::from_value(request(&Command::Browse {
            trashed: browse.view == TRASH,
            offset: number.saturating_mul(SIZE),
            limit: SIZE,
            query: browse.query.clone(),
            game: match browse.games.as_slice() {
                [only] => only.clone(),
                _ => String::new(),
            },
            games: if browse.games.len() > 1 {
                browse.games.clone()
            } else {
                Vec::new()
            },
            kind: match (browse.view, browse.kind_index) {
                (crate::app::FAVORITES, _) => "favorites",
                (SCREENSHOTS, _) | (TRASH, 3) => "screenshot",
                (SESSIONS, 1) => "unmarked_sessions",
                (SESSIONS, _) | (_, 2) => "session",
                (_, 1) => "clip",
                (TRASH, _) if screenshot_support => "all_media",
                _ => "",
            }
            .into(),
            oldest_first: browse.oldest_first,
            largest_first: browse.largest_first,
        })?)?;
        let last =
            (total.saturating_sub(1) / u64::from(SIZE)).min(u64::from(u32::MAX / SIZE)) as u32;
        if number > last {
            number = last;
            continue;
        }
        clips.truncate(SIZE as usize);
        while !games.is_empty() && games.len().is_multiple_of(clipp_protocol::GAME_PAGE_SIZE) {
            let more: Vec<String> = serde_json::from_value(request(&Command::GameNames {
                trashed: browse.view == TRASH,
                after: games.last().unwrap().clone(),
            })?)?;
            if more.is_empty() {
                break;
            }
            games.extend(more);
        }
        return Ok(Page {
            number,
            clips,
            has_next: number < last,
            games,
            catalog: Vec::new(),
        });
    }
}

#[test]
fn rapid_browsing_stops_at_the_first_non_navigation_job() {
    let (tx, rx) = mpsc::channel();
    let page = |number| Browse {
        number,
        ..Default::default()
    };
    tx.send(Job::Browse(page(2))).unwrap();
    tx.send(Job::Favorite("clip".into(), true)).unwrap();
    tx.send(Job::Browse(page(3))).unwrap();
    let mut pending = None;
    assert_eq!(latest_browse(page(1), &rx, &mut pending).number, 2);
    assert!(matches!(pending, Some(Job::Favorite(_, true))));
    assert!(matches!(rx.try_recv(),Ok(Job::Browse(b)) if b.number==3));
}
