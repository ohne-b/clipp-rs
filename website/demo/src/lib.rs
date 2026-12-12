use slint::{ComponentHandle, Model, ModelRc, SharedString};
use wasm_bindgen::prelude::*;

mod library;
mod settings;
slint::include_modules!();

// Only the sample player and the preview's own window are backed by browser APIs.
#[wasm_bindgen(js_namespace = previewMedia)]
extern "C" {
    fn play(id: &str);
    fn stop();
    fn hover(id: &str);
    fn layout(id: &str, rect: &[f32], favorite: bool);
    fn toggle();
    fn mute();
    fn seek(ratio: f32);
    fn download(id: &str, image: bool);
    fn window_action(action: &str);
}

fn strings(values: &[&str]) -> ModelRc<SharedString> {
    values
        .iter()
        .map(|s| SharedString::from(*s))
        .collect::<Vec<_>>()
        .as_slice()
        .into()
}

fn clock(seconds: f32) -> SharedString {
    let n = seconds as u32;
    format!("{}:{:02}", n / 60, n % 60).into()
}

fn desktop_only(ui: &Dashboard) {
    ui.set_message("This action needs the Windows app.".into());
}

// The JS host owns this handle until the preview frame is closed.
#[wasm_bindgen]
pub struct Preview(Dashboard);

#[wasm_bindgen]
impl Preview {
    #[wasm_bindgen(constructor)]
    pub fn launch() -> Result<Preview, JsValue> {
        // Spawn the event loop so winit returns control to the JavaScript host.
        let backend = i_slint_backend_winit::Backend::builder()
            .with_spawn_event_loop(true)
            .build()?;
        slint::platform::set_platform(Box::new(backend))
            .map_err(|e| JsError::new(&e.to_string()))?;
        let ui = Dashboard::new()?;
        ui.set_connected(true);
        ui.on_window_close(|| window_action("close"));
        ui.on_window_minimize(|| window_action("close"));
        ui.on_window_toggle_maximize(|| window_action("resize"));
        ui.on_open_repository(|| window_action("github"));
        ui.on_open_notices(|| window_action("notices"));
        ui.on_release_notes(|| window_action("releases"));
        ui.on_play_toggle(toggle);
        ui.on_mute_toggle(mute);
        ui.on_seek(seek);
        ui.global::<Store>().on_playback_time(clock);
        ui.global::<Store>().on_toggle_preview_sound(|_| mute());
        let weak = ui.as_weak();
        ui.on_export_file(move || {
            let ui = weak.unwrap();
            let store = ui.global::<Store>();
            download(
                &store.get_selected_clip().id,
                store.get_selected_screenshot(),
            );
        });
        let weak = ui.as_weak();
        ui.global::<Store>().on_toggle_fullscreen(move || {
            let ui = weak.unwrap();
            let store = ui.global::<Store>();
            store.set_player_fullscreen(!store.get_player_fullscreen());
        });
        settings::connect(&ui);
        ui.global::<BrowserPreview>().on_layout(
            |id, x, y, w, h, top, bottom, inset, size, radius, favorite| {
                layout(
                    &id,
                    &[x, y, w, h, top, bottom, inset, size, radius],
                    favorite,
                );
            },
        );
        library::connect(&ui);
        ui.show()?;
        slint::run_event_loop()?;
        Ok(Self(ui))
    }

    // Let Slint draw its original SVGs at the backing resolution of the canvas.
    pub fn render_scale(&self, scale_factor: f32) {
        self.0
            .window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor });
    }

    pub fn back(&self) -> bool {
        if self.0.global::<Store>().get_player_fullscreen() {
            self.0.global::<Store>().set_player_fullscreen(false);
        } else if self.0.get_player_open() {
            self.0.invoke_history_step(false);
        } else {
            return false;
        }
        true
    }

    pub fn video_rect(&self) -> Vec<f32> {
        let ui = &self.0;
        let overlay = ui.get_video_overlay();
        vec![
            ui.get_video_x(),
            ui.get_video_y(),
            ui.get_video_width(),
            ui.get_video_height(),
            overlay.x,
            overlay.y,
            overlay.width,
            overlay.height,
        ]
    }

    pub fn playback(&self, time: f32, duration: f32, playing: bool, muted: bool) {
        let ui = &self.0;
        ui.set_muted(muted);
        ui.set_playing(playing);
        ui.set_clip_duration(duration);
        ui.set_play_position(time / duration);
        ui.set_time_label(format!("{} / {}", clock(time), clock(duration)).into());
    }

    pub fn preview_progress(&self, progress: f32, muted: bool) {
        let store = self.0.global::<Store>();
        store.set_preview_progress(progress);
        store.set_preview_muted(muted);
    }
}
