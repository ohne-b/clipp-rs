use super::{App, SETTINGS};
use crate::{Dashboard, Store, platform::preview::Preview};
use slint::{ComponentHandle, Image, TimerMode};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[cfg(test)]
mod tests;

pub(super) fn attach(ui: &Dashboard, app: &Rc<RefCell<App>>) {
    let weak = ui.as_weak();
    let owner = Rc::downgrade(app);
    ui.global::<Store>().on_toggle_preview_sound(move |id| {
        let (Some(ui), Some(owner)) = (weak.upgrade(), owner.upgrade()) else {
            return;
        };
        let store = ui.global::<Store>();
        if store.get_preview_id() != id {
            store.invoke_hover_clip(id.clone(), true);
        }
        if store.get_preview_id() == id {
            let muted = !store.get_preview_muted();
            let mut state = owner.borrow_mut();
            match state.preview.as_ref().map(|p| p.set_muted(muted)) {
                Some(Err(e)) => super::message(&ui, format!("Could not change preview audio. {e}")),
                _ => {
                    state.audible_preview = (!muted).then_some(id);
                    store.set_preview_muted(muted);
                }
            }
        }
    });
    let weak = ui.as_weak();
    let app = Rc::downgrade(app);
    ui.global::<Store>().on_hover_clip(move |id, entered| {
        let (Some(ui), Some(owner)) = (weak.upgrade(), app.upgrade()) else {
            return;
        };
        let store = ui.global::<Store>();
        let mut state = owner.borrow_mut();
        if !entered {
            if store.get_preview_id() == id && !id.is_empty() {
                let weak = ui.as_weak();
                let owner = Rc::downgrade(&owner);
                // Windows can briefly report a leave as the pointer crosses a card control.
                state.preview_leave.start(
                    TimerMode::SingleShot,
                    Duration::from_millis(100),
                    move || {
                        if let (Some(ui), Some(owner)) = (weak.upgrade(), owner.upgrade()) {
                            owner.borrow_mut().stop_preview(&ui);
                        }
                    },
                );
            }
            return;
        }
        state.preview_leave.stop();
        if store.get_preview_id() == id {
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
        if clip.duration_ms == 0 {
            return;
        }
        store.set_preview_muted(state.audible_preview.as_ref() != Some(&id));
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
                let mut state = owner.borrow_mut();
                let muted = ui.global::<Store>().get_preview_muted();
                let Ok(decoder) = Preview::open(&path, &mut state.media, muted) else {
                    state.stop_preview(&ui);
                    return;
                };
                state.preview = Some(decoder);
                let owner = Rc::downgrade(&owner);
                let weak = ui.as_weak();

                state.preview_timer.start(
                    TimerMode::Repeated,
                    Duration::from_millis(83),
                    move || {
                        let (Some(ui), Some(owner)) = (weak.upgrade(), owner.upgrade()) else {
                            return;
                        };
                        let mut state = owner.borrow_mut();
                        let Some(preview) = &mut state.preview else {
                            return;
                        };
                        match preview.frame() {
                            Ok(Some((image, progress, has_audio))) => {
                                let store = ui.global::<Store>();
                                store.set_preview_frame(image);
                                store.set_preview_progress(progress);
                                store.set_preview_has_audio(has_audio);
                            }
                            Err(_) => state.stop_preview(&ui),
                            Ok(None) => (),
                        }
                    },
                );
            },
        );
    });
}

impl App {
    pub(super) fn stop_preview(&mut self, ui: &Dashboard) {
        self.preview_leave.stop();
        self.preview_timer.stop();
        self.preview = None;
        let store = ui.global::<Store>();
        store.set_preview_id("".into());
        store.set_preview_frame(Image::default());
        store.set_preview_progress(0.);
        store.set_preview_has_audio(false);
        store.set_preview_muted(true);
    }
}
