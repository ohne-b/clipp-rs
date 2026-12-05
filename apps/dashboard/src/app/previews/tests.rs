use super::*;
use crate::platform::{ComApartment, frame};
use slint::{
    LogicalPosition, Timer,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Instant;

// The private-desktop verifier supplies two fixture clips and starts its own recorder.
#[test]
#[ignore = "requires a private Windows desktop and a recorder with two fixture clips"]
fn hover_two_cards_and_leave() -> anyhow::Result<()> {
    anyhow::ensure!(clipp_protocol::scope()?.starts_with("verify-"));
    let _com = ComApartment::init()?;
    let ui = Dashboard::new()?;
    let app = super::super::attach(&ui, None)?;
    let mut native_frame = None;
    let weak = ui.as_weak();
    let timer = Timer::default();
    let start = Instant::now();
    let mut phase = 0;
    let mut first_id = slint::SharedString::default();
    let mut first_pixels = Vec::new();
    let completed = Rc::new(std::cell::Cell::new(false));
    let result = Rc::clone(&completed);
    timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
        let ui = weak.unwrap();
        if start.elapsed() > Duration::from_secs(18) {
            eprintln!(
                "Hover verification timed out in phase {phase}: {}",
                ui.global::<Store>().get_preview_id()
            );
            ui.hide().unwrap();
            return;
        }
        let store = ui.global::<Store>();
        let point = |x| WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, 245.),
        };
        let click = |x, y| {
            let position = LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            ui.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        match phase {
            0 if app.borrow().page.clips.len() >= 2 => {
                native_frame.get_or_insert_with(|| {
                    frame::InstanceWindow::attach(&ui, frame::instance_marker().unwrap()).unwrap()
                });
                ui.window().dispatch_event(point(310.));
            }
            1 if !store.get_preview_id().is_empty() => {
                click(282., 349.);
                assert!(!ui.get_player_open());
                assert!(!store.get_preview_muted());
            }
            2 if store.get_preview_progress() > 0. => {
                first_id = store.get_preview_id();
                first_pixels = store
                    .get_preview_frame()
                    .to_rgba8()
                    .unwrap()
                    .as_bytes()
                    .to_vec();
            }
            3 if store.get_preview_progress() > 0.10
                && store
                    .get_preview_frame()
                    .to_rgba8()
                    .is_some_and(|p| p.as_bytes() != first_pixels) =>
            {
                ui.window().dispatch_event(WindowEvent::PointerExited);
                ui.window().dispatch_event(point(310.));
                assert_eq!(store.get_preview_id(), first_id);
                assert!(app.borrow().preview.is_some());
                click(282., 349.);
                assert!(!ui.get_player_open());
                assert_eq!(store.get_preview_muted(), store.get_preview_has_audio());
                assert!(app.borrow().requested_clip.is_none());
                click(678., 349.);
            }
            4 if ui.get_playback_ready() && store.get_player_fullscreen() => {
                assert!(app.borrow().preview.is_none());
                store.invoke_toggle_fullscreen();
                click(72., 24.);
                assert!(!ui.get_player_open());
                ui.window().dispatch_event(point(870.));
            }
            5 if store.get_preview_progress() > 0. && store.get_preview_id() != first_id => {
                assert!(store.get_preview_muted());
                let audio = store.get_preview_has_audio();
                click(742., 349.);
                assert_eq!(store.get_preview_muted(), !audio);
                assert_eq!(app.borrow().preview.as_ref().unwrap().muted(), !audio);
                assert!(app.borrow().requested_clip.is_none());
                assert!(!ui.get_player_open());
                ui.window().dispatch_event(WindowEvent::PointerExited);
            }
            6 if store.get_preview_id().is_empty() && app.borrow().preview.is_none() => {
                assert_eq!(store.get_preview_frame().size().width, 0);
                click(870., 245.);
            }
            7 if ui.get_playback_ready() && !store.get_player_fullscreen() => {
                click(72., 24.);
                result.set(!ui.get_player_open() && app.borrow().player.is_none());
                ui.hide().unwrap();
            }
            _ => return,
        }
        phase += 1;
    });
    ui.run()?;
    anyhow::ensure!(
        completed.get(),
        "Hover did not produce moving video and release it on exit"
    );
    Ok(())
}
