use super::{App, SETTINGS};
use crate::{
    Dashboard, Store,
    platform::preview::{FPS, HEIGHT, Preview, WIDTH},
};
use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, TimerMode};
use std::{cell::RefCell, rc::Rc, sync::mpsc::TryRecvError, time::Duration};

#[cfg(test)]
mod tests;

pub(super) fn attach(ui: &Dashboard, app: &Rc<RefCell<App>>) {
    let weak = ui.as_weak();
    let app = Rc::downgrade(app);
    ui.global::<Store>().on_hover_clip(move |id, entered| {
        let (Some(ui), Some(owner)) = (weak.upgrade(), app.upgrade()) else {
            return;
        };
        let store = ui.global::<Store>();
        let mut state = owner.borrow_mut();
        if !entered {
            if store.get_preview_id() == id {
                state.stop_preview(&ui);
            }
            return;
        }
        state.stop_preview(&ui);
        if id.is_empty() || ui.get_player_open() || ui.get_page() == SETTINGS {
            return;
        }
        let Some(clip) = state
            .page
            .clips
            .iter()
            .find(|clip| clip.id == id.as_str() && clip.kind != "screenshot")
        else {
            return;
        };
        let path = clip.path.clone();
        let duration = clip.duration_ms;
        if duration == 0 {
            return;
        }
        store.set_preview_id(id.clone());
        let weak = ui.as_weak();
        let owner = Rc::downgrade(&owner);
        state.preview_timer.start(
            TimerMode::SingleShot,
            Duration::from_millis(220),
            move || {
                let (Some(ui), Some(owner)) = (weak.upgrade(), owner.upgrade()) else {
                    return;
                };
                if ui.global::<Store>().get_preview_id() != id {
                    return;
                }
                let Ok(decoder) = Preview::open(&path) else {
                    return;
                };
                let mut state = owner.borrow_mut();
                state.preview = Some(decoder);
                let owner = Rc::downgrade(&owner);
                let weak = ui.as_weak();
                let mut frame = 0u64;
                state.preview_timer.start(
                    TimerMode::Repeated,
                    Duration::from_micros(1_000_000 / u64::from(FPS)),
                    move || {
                        let (Some(ui), Some(owner)) = (weak.upgrade(), owner.upgrade()) else {
                            return;
                        };
                        let mut state = owner.borrow_mut();
                        let Some(preview) = &state.preview else {
                            return;
                        };
                        match preview.frames.try_recv() {
                            Ok(pixels) => {
                                let store = ui.global::<Store>();
                                let buffer = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                                    &pixels, WIDTH, HEIGHT,
                                );
                                store.set_preview_frame(Image::from_rgb8(buffer));
                                store.set_preview_progress(
                                    ((frame * 1000 / u64::from(FPS)) % duration) as f32
                                        / duration as f32,
                                );
                                frame += 1;
                            }
                            Err(TryRecvError::Disconnected) => state.stop_preview(&ui),
                            Err(TryRecvError::Empty) => (),
                        }
                    },
                );
            },
        );
    });
}

impl App {
    pub(super) fn stop_preview(&mut self, ui: &Dashboard) {
        self.preview_timer.stop();
        self.preview = None;
        let store = ui.global::<Store>();
        store.set_preview_id("".into());
        store.set_preview_frame(Image::default());
        store.set_preview_progress(0.);
    }
}
