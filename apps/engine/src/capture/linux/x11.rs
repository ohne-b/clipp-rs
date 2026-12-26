//! X11 source discovery. Tickets expire on DestroyNotify, even if a client
//! immediately creates a window with the same XID.
use anyhow::{Context, Result, ensure};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{
    collections::HashMap,
    fs,
    hash::{BuildHasher, RandomState},
    path::PathBuf,
    sync::{LazyLock, Mutex, MutexGuard},
};
use x11rb::{
    connection::Connection,
    protocol::{Event, randr::ConnectionExt as _, xproto::*},
    rust_connection::RustConnection,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Monitor {
    pub output: Atom,
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Ticket {
    pub xid: Window,
    pub id: u64,
}

pub(super) struct Desktop {
    pub connection: RustConnection,
    pub root: Window,
    watched: HashMap<Window, Ticket>,
    next: u64,
    clients: Atom,
    title: Atom,
    pid: Atom,
    active: Atom,
}

// A ticket is only meaningful on the original connection. Never reconnect
// behind the recorder's back and interpret a ticket on another X server.
static DESKTOP: LazyLock<Result<Mutex<Desktop>, String>> =
    LazyLock::new(|| Desktop::open().map(Mutex::new).map_err(|e| e.to_string()));

pub(super) fn desktop() -> Result<MutexGuard<'static, Desktop>> {
    let desktop = DESKTOP.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut desktop = desktop.lock().unwrap();
    desktop.sync()?;
    Ok(desktop)
}

impl Desktop {
    fn open() -> Result<Self> {
        let (connection, screen) = x11rb::connect(None)?;
        let root = connection.setup().roots[screen].root;
        let atom = |name: &[u8]| -> Result<Atom> {
            Ok(connection.intern_atom(false, name)?.reply()?.atom)
        };
        Ok(Self {
            root,
            clients: atom(b"_NET_CLIENT_LIST")?,
            title: atom(b"_NET_WM_NAME")?,
            pid: atom(b"_NET_WM_PID")?,
            active: atom(b"_NET_ACTIVE_WINDOW")?,
            connection,
            watched: HashMap::new(),
            // A dashboard can outlive this recorder and still hold its picker
            // choices. Start each X connection above legacy 32-bit IDs and
            // leave room for monotonic allocation without reusing tickets.
            next: (RandomState::new().hash_one(std::process::id()) >> 1) | (1 << 32),
        })
    }

    fn sync(&mut self) -> Result<()> {
        self.connection.get_input_focus()?.reply()?;
        while let Some(event) = self.connection.poll_for_event()? {
            if let Event::DestroyNotify(event) = event {
                self.watched.remove(&event.window);
            }
        }
        Ok(())
    }

    pub fn monitors(&self) -> Result<Vec<Monitor>> {
        let reply = self
            .connection
            .randr_get_monitors(self.root, true)?
            .reply()?;
        let mut monitors = reply.monitors;
        monitors.sort_by_key(|m| (!m.primary, m.x, m.y));
        Ok(monitors
            .into_iter()
            .map(|m| Monitor {
                output: m.name,
                x: m.x,
                y: m.y,
                width: m.width,
                height: m.height,
            })
            .collect())
    }

    // Both the display order and the numeric atom can change between logins.
    // Use the RandR name only at selection time, never in the frame loop.
    pub fn display_id(&self, monitor: Monitor) -> Result<String> {
        let name = self.connection.get_atom_name(monitor.output)?.reply()?.name;
        ensure!((1..=768).contains(&name.len()), "Invalid X11 monitor name");
        Ok(format!("display:x11:{}", URL_SAFE_NO_PAD.encode(name)))
    }

    fn property(&self, window: Window, atom: Atom) -> Option<GetPropertyReply> {
        self.connection
            .get_property(false, window, atom, AtomEnum::ANY, 0, 512)
            .ok()?
            .reply()
            .ok()
    }

    fn title(&self, window: Window) -> Option<String> {
        let bytes = [self.title, AtomEnum::WM_NAME.into()]
            .into_iter()
            .filter_map(|atom| self.property(window, atom))
            .find(|p| p.format == 8 && !p.value.is_empty())?
            .value;
        let name: String = String::from_utf8_lossy(&bytes)
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        (!name.trim().is_empty()).then_some(name)
    }

    pub fn windows(&mut self) -> Result<Vec<(Ticket, String)>> {
        let ids = match self
            .property(self.root, self.clients)
            .filter(|p| p.format == 32)
        {
            Some(reply) => reply.value32().unwrap().collect(),
            None => self.connection.query_tree(self.root)?.reply()?.children,
        };
        let mut items = Vec::new();
        for xid in ids.into_iter().take(256) {
            if !self.watched.contains_key(&xid) {
                let mask = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
                if self
                    .connection
                    .change_window_attributes(xid, &mask)?
                    .check()
                    .is_err()
                {
                    continue;
                }
                let ticket = Ticket { xid, id: self.next };
                self.next = self.next.checked_add(1).context("No more window tickets")?;
                self.watched.insert(xid, ticket);
            }
            if let Ok(attrs) = self.connection.get_window_attributes(xid)?.reply()
                && attrs.map_state == MapState::VIEWABLE
                && !attrs.override_redirect
                && let Some(title) = self.title(xid)
            {
                items.push((self.watched[&xid], title));
            }
        }
        self.sync()?;
        items.retain(|(t, _)| self.watched.get(&t.xid) == Some(t));
        Ok(items)
    }

    pub fn check(&self, ticket: Ticket) -> Result<()> {
        ensure!(
            self.watched.get(&ticket.xid) == Some(&ticket),
            "The selected window closed. Select a window again"
        );
        Ok(())
    }

    pub fn foreground(&self, display: Monitor) -> Option<Window> {
        let window = self.property(self.root, self.active)?.value32()?.next()?;
        let geometry = self.connection.get_geometry(window).ok()?.reply().ok()?;
        let pos = self
            .connection
            .translate_coordinates(
                window,
                self.root,
                (geometry.width / 2) as i16,
                (geometry.height / 2) as i16,
            )
            .ok()?
            .reply()
            .ok()?;
        let within = |point: i16, origin: i16, length: u16| {
            (0..i32::from(length)).contains(&(i32::from(point) - i32::from(origin)))
        };
        (within(pos.dst_x, display.x, display.width)
            && within(pos.dst_y, display.y, display.height))
        .then_some(window)
    }

    pub fn executable(&self, window: Window) -> Option<PathBuf> {
        let pid = self.property(window, self.pid)?.value32()?.next()?;
        let process = PathBuf::from(format!("/proc/{pid}"));
        let exe = fs::read_link(process.join("exe")).ok()?;
        let name = exe.file_name()?.to_str()?;
        if matches!(
            name,
            "wine" | "wine64" | "wine-preloader" | "wine64-preloader"
        ) {
            // Wine exposes the Windows program as argv[0]. Accept only
            // an existing absolute local path, never a launcher argument.
            use std::io::Read;
            let mut args = Vec::new();
            fs::File::open(process.join("cmdline"))
                .ok()?
                .take(4096)
                .read_to_end(&mut args)
                .ok()?;
            let first = std::str::from_utf8(args.split(|b| *b == 0).next()?).ok()?;
            let path = PathBuf::from(
                first
                    .strip_prefix("Z:")
                    .or_else(|| first.strip_prefix("z:"))
                    .unwrap_or(first)
                    .replace('\\', "/"),
            );
            return (clipp_protocol::executable_path(&path)
                && path.extension()?.eq_ignore_ascii_case("exe"))
            .then(|| path.canonicalize().ok())
            .flatten();
        }
        Some(exe)
    }
}

pub(super) fn default_display() -> Result<String> {
    let x = desktop()?;
    let monitor = x
        .monitors()?
        .into_iter()
        .next()
        .context("No connected display")?;
    x.display_id(monitor)
}

pub(super) fn monitor(target: &str) -> Result<Monitor> {
    let x = desktop()?;
    let mut selected = None;
    for monitor in x.monitors()? {
        if x.display_id(monitor)? == target {
            ensure!(selected.is_none(), "Ambiguous X11 display name");
            selected = Some(monitor);
        }
    }
    selected.context("The selected display is disconnected. Select a display again")
}
