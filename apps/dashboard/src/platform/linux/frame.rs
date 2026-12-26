pub(crate) use super::instance::{
    InstanceMarker, acquire_instance, instance_marker, wait_for_exit,
};
use super::{instance, shortcuts};
use crate::{Dashboard, Store};
use anyhow::Result;
use slint::{
    ComponentHandle, Timer,
    winit_030::{
        WinitWindowAccessor,
        winit::{
            event::{ElementState, MouseButton, WindowEvent},
            keyboard::ModifiersState,
            window::{CursorIcon, ResizeDirection},
        },
    },
};
use std::process::Command;

pub fn set_theme(ui: &Dashboard, choice: clipp_protocol::AppTheme) {
    ui.global::<crate::Theme>().set_selected(choice as i32);
}

pub fn leave_player_fullscreen(ui: &Dashboard) {
    if ui.global::<Store>().get_player_fullscreen() {
        ui.global::<Store>().invoke_toggle_fullscreen();
    }
}

pub struct InstanceWindow {
    _listener: Timer,
    modifiers: ModifiersState,
    edge: Option<ResizeDirection>,
}

fn open(ui: &slint::Weak<Dashboard>, url: &str) {
    match Command::new("xdg-open").arg(url).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(error) => {
            if let Some(ui) = ui.upgrade() {
                ui.set_message(format!("Could not open link. {error}").into());
            }
        }
    }
}

impl InstanceWindow {
    pub fn attach(ui: &Dashboard, marker: InstanceMarker) -> Result<Self> {
        let weak = ui.as_weak();
        ui.on_window_minimize(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_minimized(true);
            }
        });
        let weak = ui.as_weak();
        ui.on_window_toggle_maximize(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().set_maximized(!ui.window().is_maximized());
            }
        });
        let weak = ui.as_weak();
        ui.on_window_close(move || {
            if let Some(ui) = weak.upgrade() {
                let _ = ui.hide();
            }
        });
        let weak = ui.as_weak();
        ui.on_window_drag(move || {
            if let Some(ui) = weak.upgrade() {
                ui.window().with_winit_window(|w| {
                    let _ = w.drag_window();
                });
            }
        });
        let weak = ui.as_weak();
        ui.global::<Store>().on_toggle_fullscreen(move || {
            if let Some(ui) = weak.upgrade() {
                let store = ui.global::<Store>();
                let fullscreen = !store.get_player_fullscreen() && ui.get_player_open();
                ui.window().set_fullscreen(fullscreen);
                store.set_player_fullscreen(fullscreen);
            }
        });
        let weak = ui.as_weak();
        ui.on_open_discord(move || open(&weak, "https://discord.gg/fX5yC8CduV"));
        let weak = ui.as_weak();
        ui.on_open_repository(move || open(&weak, env!("CARGO_PKG_REPOSITORY")));
        let weak = ui.as_weak();
        ui.on_release_notes(move || {
            open(&weak, concat!(env!("CARGO_PKG_REPOSITORY"), "/releases"))
        });
        let weak = ui.as_weak();
        ui.on_open_notices(move || {
            open(
                &weak,
                concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/NOTICE.md"),
            )
        });
        shortcuts::attach(ui);
        Ok(Self {
            _listener: instance::listen(ui, &marker)?,
            modifiers: ModifiersState::empty(),
            edge: None,
        })
    }

    pub fn handle(&mut self, ui: &Dashboard, event: &WindowEvent) -> bool {
        if shortcuts::handle(ui, event, &mut self.modifiers) {
            return true;
        }
        let window = ui.window();
        if matches!(event, WindowEvent::Resized(_)) {
            ui.set_window_is_maximized(window.is_maximized());
        }
        if window.is_maximized() || window.is_fullscreen() || !ui.get_integrated_frame() {
            self.edge = None;
            return false;
        }
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                let size = window.size();
                let border = f64::from(window.scale_factor()) * 5.;
                let edge = |coord: f64, size: u32| {
                    if coord <= border {
                        -1
                    } else if coord >= f64::from(size) - border {
                        1
                    } else {
                        0
                    }
                };
                use ResizeDirection::*;
                self.edge = match (edge(position.x, size.width), edge(position.y, size.height)) {
                    (-1, -1) => Some(NorthWest),
                    (0, -1) => Some(North),
                    (1, -1) => Some(NorthEast),
                    (-1, 0) => Some(West),
                    (1, 0) => Some(East),
                    (-1, 1) => Some(SouthWest),
                    (0, 1) => Some(South),
                    (1, 1) => Some(SouthEast),
                    _ => None,
                };
                window.with_winit_window(|w| {
                    w.set_cursor(self.edge.map(CursorIcon::from).unwrap_or_default())
                });
            }
            WindowEvent::CursorLeft { .. } => self.edge = None,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if let Some(edge) = self.edge {
                    return window
                        .with_winit_window(|w| w.drag_resize_window(edge).is_ok())
                        .unwrap_or_default();
                }
            }
            _ => {}
        }
        false
    }
}
