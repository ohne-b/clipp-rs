mod editor;
mod events;
mod library;
mod navigation;
mod playback;
mod presets;
mod previews;
mod recorder;
mod resize;
mod updates;

use crate::{
    Dashboard,
    platform::{
        client::{self, Browse, Job, Page, Update},
        frame,
        player::{PlaybackRuntime, Player},
    },
};
use anyhow::{Result, ensure};
use clipp_protocol::{Clip, Command, Settings, Sources, UpdateStatus};
use navigation::{DetailRequest, History};
use slint::{ComponentHandle, SharedString, Timer};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};

struct App {
    jobs: SyncSender<Job>,
    updates: Receiver<Update>,
    client_thread: Option<std::thread::JoinHandle<()>>,
    settings: Option<Settings>,
    settings_choices: crate::features::settings::SavedChoices,
    submitted_settings: Option<Settings>,
    pending_settings: usize,
    executable: Option<PathBuf>,
    registered_directory: Option<PathBuf>,
    update: UpdateStatus,
    checked_on_launch: bool,
    last_event: String,
    browse: Browse,
    page: Page,
    thumbnails: crate::features::library::Thumbnails,
    details: crate::features::library::Loader,
    pending_trash: std::collections::VecDeque<clipp_protocol::TrashAction>,
    pending_favorites: std::collections::HashMap<String, (usize, bool)>,
    sources: Sources,
    sources_checked: Option<std::time::Instant>,
    presets: Vec<clipp_protocol::GamePreset>,
    preset_editor: Option<presets::Editor>,
    pending_presets: usize,
    history: History,
    pending_clip: Option<String>,
    next_detail: u64,
    requested_clip: Option<DetailRequest>,
    selected: Option<Clip>,
    editor: Option<editor::Session>,
    render: editor::Output,
    player: Option<Player>,
    last_audible_volume: u8,
    player_timer: Timer,
    preview: Option<crate::platform::preview::Preview>,
    audible_preview: Option<SharedString>,
    media: Option<PlaybackRuntime>,
    preview_timer: Timer,
    preview_leave: Timer,
    search_timer: Timer,
    mic_timer: Timer,
    meter: Option<crate::platform::microphone::Meter>,
}

pub(crate) fn run() -> Result<()> {
    let mut args = std::env::args().skip(1).peekable();
    #[cfg(target_os = "linux")]
    if args.next_if(|arg| arg == "--after-update").is_some() {
        frame::wait_for_exit()?;
    }
    let software = args.next_if(|arg| arg == "--software-rendering").is_some();
    let clip = match args.next().as_deref() {
        None => None,
        Some("--play") => {
            let id = args.next().unwrap_or_default();
            ensure!(
                !id.is_empty() && id.len() <= 128 && args.next().is_none(),
                "Usage: clipp-dashboard [--play CLIP-ID]"
            );
            Some(id)
        }
        _ => anyhow::bail!("Usage: clipp-dashboard [--play CLIP-ID]"),
    };
    if clipp_protocol::installation_in_progress() {
        return Ok(());
    }
    let marker = frame::instance_marker()?;
    let Some(instance) = frame::acquire_instance(&marker, clip.as_deref())? else {
        return Ok(());
    };
    if clipp_protocol::installation_in_progress() {
        return Ok(());
    }
    #[cfg(windows)]
    let _com = crate::platform::ComApartment::init()?;
    let client = client::start()?;
    let accelerated = !software && client.acceleration == Some(true);
    let ready = Rc::new(std::cell::Cell::new(false));
    launch_dashboard(
        accelerated,
        &ready,
        || run_window(marker, clip, client, accelerated, ready.clone()),
        || {
            drop(instance);
            std::process::Command::new(std::env::current_exe()?)
                .arg("--software-rendering")
                .args(std::env::args_os().skip(1))
                .spawn()?;
            Ok(())
        },
    )
}

fn launch_dashboard(
    accelerated: bool,
    ready: &std::cell::Cell<bool>,
    launch: impl FnOnce() -> Result<()>,
    retry_software: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if !accelerated {
        return launch();
    }
    // Slint may panic when no OpenGL configuration matches. Its backend is process-global.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(launch)) {
        Ok(Ok(())) => return Ok(()),
        Ok(Err(error)) if ready.get() => return Err(error),
        Err(panic) if ready.get() => std::panic::resume_unwind(panic),
        _ => {}
    }
    retry_software()
}

fn run_window(
    marker: frame::InstanceMarker,
    clip: Option<String>,
    client: client::Client,
    accelerated: bool,
    ready: Rc<std::cell::Cell<bool>>,
) -> Result<()> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name(if accelerated { "femtovg" } else { "software" }.into())
        .select()?;
    let ui = Dashboard::new()?;
    #[cfg(target_os = "linux")]
    {
        let system = std::env::var_os("CLIPP_SYSTEM_TITLEBAR").is_some_and(|v| v == "1");
        ui.set_integrated_frame(!system);
        ui.global::<crate::Store>().set_system_titlebar(system);
    }
    ui.global::<crate::Store>()
        .set_software_fallback(!accelerated && client.acceleration != Some(false));
    crate::diagnostics::attach(&ui);
    let app = attach(&ui, clip, client)?;
    let mut instance = None;
    let mut marker = Some(marker);
    let weak = ui.as_weak();
    use slint::winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent};
    let closing = app.clone();
    let mut resize = resize::Resize::default();
    ui.window().on_winit_window_event(move |window, event| {
        if matches!(
            event,
            WindowEvent::Focused(false) | WindowEvent::Occluded(true)
        ) && let Some(ui) = weak.upgrade()
            && !ui.global::<crate::Store>().get_preview_id().is_empty()
            && let Ok(mut state) = app.try_borrow_mut()
        {
            state.stop_preview(&ui);
        }
        if window.has_winit_window()
            && let Some(marker) = marker.take()
            && let Some(ui) = weak.upgrade()
        {
            ready.set(true);
            match frame::InstanceWindow::attach(&ui, marker) {
                Ok(window) => instance = Some(window),
                Err(error) => ui.set_message(error.to_string().into()),
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(frame) = instance.as_mut()
            && let Some(ui) = weak.upgrade()
            && frame.handle(&ui, event)
        {
            return EventResult::PreventDefault;
        }
        if let Some(ui) = weak.upgrade()
            && resize.defer(&ui, event)
        {
            return EventResult::PreventDefault;
        }
        let _keep_alive = &instance;
        EventResult::Propagate
    });
    let result = ui.run();
    let mut app = closing.borrow_mut();
    // Closing immediately after an edit must still let the recorder acknowledge it.
    app.updates = std::sync::mpsc::channel().1;
    let _ = app.jobs.send(Job::Stop);
    if let Some(worker) = app.client_thread.take() {
        let _ = worker.join();
    }
    result?;
    Ok(())
}

fn attach(
    ui: &Dashboard,
    clip: Option<String>,
    client: client::Client,
) -> Result<Rc<RefCell<App>>> {
    client
        .attach
        .send(ui.as_weak())
        .map_err(|_| anyhow::anyhow!("Recorder worker stopped"))?;
    let app = bind_dashboard(ui, clip, client.jobs, client.updates);
    app.borrow_mut().client_thread = Some(client.worker);
    app.borrow().connect(ui);
    Ok(app)
}

fn bind_dashboard(
    ui: &Dashboard,
    pending_clip: Option<String>,
    jobs: SyncSender<Job>,
    updates: Receiver<Update>,
) -> Rc<RefCell<App>> {
    ui.global::<crate::Store>()
        .set_linux(cfg!(target_os = "linux"));
    let executable = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .ok();
    let registered_directory = clipp_protocol::installed_directory().ok();
    let update = updates::for_dashboard(
        UpdateStatus::default(),
        executable.as_deref(),
        registered_directory.as_deref(),
    );
    ui.set_update(updates::update_view(&update));
    let app = Rc::new(RefCell::new(App {
        jobs,
        updates,
        client_thread: None,
        settings: None,
        settings_choices: Default::default(),
        submitted_settings: None,
        pending_settings: 0,
        executable,
        registered_directory,
        update,
        checked_on_launch: false,
        last_event: String::new(),
        browse: Browse::default(),
        page: Page::default(),
        thumbnails: Default::default(),
        details: Default::default(),
        pending_trash: Default::default(),
        pending_favorites: Default::default(),
        sources: Sources::default(),
        sources_checked: None,
        presets: Vec::new(),
        preset_editor: None,
        pending_presets: 0,
        history: History::new(),
        pending_clip,
        next_detail: 0,
        requested_clip: None,
        selected: None,
        editor: None,
        render: Default::default(),
        player: None,
        last_audible_volume: 100,
        audible_preview: None,
        media: None,
        player_timer: Timer::default(),
        preview: None,
        preview_timer: Timer::default(),
        preview_leave: Timer::default(),
        search_timer: Timer::default(),
        mic_timer: Timer::default(),
        meter: None,
    }));

    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    events::attach(ui, &app);
    app
}

impl App {
    fn connect(&self, ui: &Dashboard) {
        if self.send(ui, Job::Connect) {
            ui.set_connecting(true);
            ui.set_message(Default::default());
        }
    }

    fn send(&self, ui: &Dashboard, job: Job) -> bool {
        match self.jobs.try_send(job) {
            Ok(()) => return true,
            Err(TrySendError::Full(_)) => message(ui, "Recorder busy. Try again in a moment."),
            Err(TrySendError::Disconnected(_)) => message(ui, "The recorder connection closed"),
        }
        false
    }

    fn request(&self, ui: &Dashboard, command: Command) {
        self.send(ui, Job::Request(command));
    }
}

fn message(ui: &Dashboard, text: impl Into<SharedString>) {
    ui.set_message(text.into());
}

#[test]
fn only_accelerated_startup_failures_retry_in_software() {
    let ready = std::cell::Cell::new(false);
    let fail = || anyhow::bail!("renderer failed");
    let retry = || Ok(());
    assert!(launch_dashboard(false, &ready, fail, retry).is_err());
    assert!(launch_dashboard(true, &ready, fail, retry).is_ok());
    assert!(launch_dashboard(true, &ready, || panic!("no GL config"), retry).is_ok());
    assert!(launch_dashboard(true, &ready, || Ok(()), fail).is_ok());
    ready.set(true);
    assert!(launch_dashboard(true, &ready, fail, retry).is_err());
}
