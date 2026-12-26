mod shortcuts;

use crate::{capture::WindowOffers, runtime::Event};
use anyhow::Result;
use ksni::{
    MenuItem,
    blocking::{Handle, TrayMethods},
    menu::StandardItem,
};
use shortcuts::Shortcuts;
use std::{cell::Cell, os::unix::net::UnixDatagram, process::Command, sync::mpsc::SyncSender};

fn launch(command: &mut Command) {
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

fn open() {
    if let Ok(exe) = std::env::current_exe() {
        launch(&mut Command::new(exe.with_file_name("clipp-dashboard")));
    }
}

struct Menu {
    events: SyncSender<Event>,
    active: bool,
    recording: bool,
}
impl Menu {
    fn item(label: &str, enabled: bool, event: fn() -> Event) -> MenuItem<Self> {
        StandardItem {
            label: label.into(),
            enabled,
            activate: Box::new(move |menu: &mut Self| {
                let _ = menu.events.try_send(event());
            }),
            ..Default::default()
        }
        .into()
    }
}
impl ksni::Tray for Menu {
    fn id(&self) -> String {
        "clipp-rs".into()
    }
    fn title(&self) -> String {
        "clipp-rs".into()
    }
    fn icon_name(&self) -> String {
        "clipp-rs".into()
    }
    fn icon_theme_path(&self) -> String {
        std::env::var_os("APPDIR")
            .map(|dir| {
                std::path::Path::new(&dir)
                    .join("usr/share/icons")
                    .display()
                    .to_string()
            })
            .unwrap_or_default()
    }
    fn activate(&mut self, _: i32, _: i32) {
        open()
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Open clipp-rs".into(),
                activate: Box::new(|_| open()),
                ..Default::default()
            }
            .into(),
            Self::item("Save replay", self.active, || Event::Save),
            Self::item(
                if self.recording {
                    "Stop recording"
                } else {
                    "Record session"
                },
                true,
                || Event::Toggle,
            ),
            Self::item("Add bookmark", self.recording, || Event::Bookmark),
            Self::item("Take screenshot", true, || Event::Screenshot),
            MenuItem::Separator,
            Self::item("Quit", true, || Event::Quit),
        ]
    }
}

pub struct Tray {
    pub(crate) windows: WindowOffers,
    handle: Option<Handle<Menu>>,
    shortcuts: Option<Shortcuts>,
    state: Cell<(bool, bool)>,
}

pub fn spawn(events: SyncSender<Event>) -> Result<Tray> {
    let desktop = clipp_protocol::scope()? == "app";
    let shortcuts = desktop
        .then(|| Shortcuts::start(events.clone()))
        .transpose()?;
    // GNOME can lack a tray host. Dashboard and IPC remain available.
    let handle = desktop
        .then(|| {
            Menu {
                events,
                active: false,
                recording: false,
            }
            .assume_sni_available(true)
            .spawn()
            .ok()
        })
        .flatten();
    Ok(Tray {
        windows: WindowOffers::default(),
        handle,
        shortcuts,
        state: Cell::default(),
    })
}

impl Tray {
    pub fn bind(&self, settings: &clipp_protocol::Settings) -> Result<()> {
        let keys = super::bindings(settings)?;
        if let Some(shortcuts) = &self.shortcuts {
            shortcuts.bind(keys)
        }
        Ok(())
    }
    pub fn set_capture_state(&self, active: bool, recording: bool) {
        if let Some(handle) = &self.handle
            && self.state.replace((active, recording)) != (active, recording)
        {
            handle.update(|menu| {
                menu.active = active;
                menu.recording = recording;
            });
        }
    }
    pub fn notify(&self, s: &str) {
        if self.shortcuts.is_some() {
            launch(Command::new("notify-send").args(["--app-name=clipp-rs", "--", "clipp-rs", s]));
        }
    }
    pub fn close(self) {
        if let Ok(dir) = clipp_protocol::runtime_dir()
            && let Ok(socket) = UnixDatagram::unbound()
        {
            let _ = socket.send_to(b"quit", dir.join("dashboard.sock"));
        }
    }
}

pub(crate) fn recording_sound() {
    if clipp_protocol::scope().is_ok_and(|s| s == "app") {
        launch(Command::new("canberra-gtk-play").args(["-i", "message"]));
    }
}
