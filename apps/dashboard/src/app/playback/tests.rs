#![cfg(windows)]
use super::*;
use crate::{
    Store,
    platform::{ComApartment, frame},
};
use slint::{
    LogicalPosition, Timer,
    platform::{PointerEventButton, WindowEvent},
};
use std::{cell::Cell, rc::Rc, time::Instant};

#[test]
#[ignore = "requires a private Windows desktop and a recorder with an audio-enabled fixture clip"]
fn hover_drag_and_save_playback_volume() -> Result<()> {
    anyhow::ensure!(clipp_protocol::scope()?.starts_with("verify-"));
    let _com = ComApartment::init()?;
    let ui = Dashboard::new()?;
    let app = super::super::attach(&ui, None, crate::platform::client::start()?)?;
    let weak = ui.as_weak();
    let timer = Timer::default();
    let started = Instant::now();
    let passed = Rc::new(Cell::new(false));
    let finished = passed.clone();
    let mut phase = 0;
    let mut native_frame = None;
    timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
        let ui = weak.unwrap();
        if started.elapsed() > Duration::from_secs(18) {
            eprintln!("Volume verification timed out in phase {phase}");
            ui.hide().unwrap();
            return;
        }
        let store = ui.global::<Store>();
        let dispatch = |event| ui.window().dispatch_event(event);
        let button = PointerEventButton::Left;
        match phase {
            0 => {
                let id = app.borrow().page.clips.first().map(|clip| clip.id.clone());
                let Some(id) = id else { return };
                native_frame.get_or_insert_with(|| {
                    frame::InstanceWindow::attach(&ui, frame::instance_marker().unwrap()).unwrap()
                });
                app.borrow_mut().open(&ui, &id);
            }
            1 if ui.get_playback_ready() && store.get_playback_has_audio() => {
                assert_eq!(ui.get_player_volume_overlay().width, 0.);
                let size = ui.window().size().to_logical(ui.window().scale_factor());
                let pointer = LogicalPosition::new(size.width - 66., size.height - 28.);
                dispatch(WindowEvent::PointerMoved { position: pointer });
            }
            2 => {
                let popup = ui.get_player_volume_overlay();
                assert!(popup.width > 0., "hover didn't reveal the volume slider");
                let point = |y| LogicalPosition::new(popup.x + popup.width / 2., popup.y + y);
                dispatch(WindowEvent::PointerMoved {
                    position: point(66.),
                });
                dispatch(WindowEvent::PointerPressed {
                    position: point(66.),
                    button,
                });
                dispatch(WindowEvent::PointerMoved {
                    position: point(48.4),
                });
                // Multiple moves before the next timer tick should only submit
                // the latest level to the audio engine.
                dispatch(WindowEvent::PointerMoved {
                    position: point(38.),
                });
                dispatch(WindowEvent::PointerMoved {
                    position: point(48.4),
                });
            }
            3 => {
                let popup = ui.get_player_volume_overlay();
                let point = |y| LogicalPosition::new(popup.x + popup.width / 2., popup.y + y);
                assert_eq!(store.get_playback_volume(), 57);
                let volume = app.borrow().player.as_ref().unwrap().volume_for_test();
                assert!((volume - 0.57).abs() < 0.001);
                // Release must commit immediately, even before another tick.
                dispatch(WindowEvent::PointerMoved {
                    position: point(54.),
                });
                dispatch(WindowEvent::PointerReleased {
                    position: point(54.),
                    button,
                });
                assert_eq!(store.get_playback_volume(), 50);
                let volume = app.borrow().player.as_ref().unwrap().volume_for_test();
                assert!((volume - 0.50).abs() < 0.001);
                dispatch(WindowEvent::PointerExited);
            }
            4 if app.borrow().pending_settings == 0
                && ui.get_player_volume_overlay().width == 0. =>
            {
                assert_eq!(
                    app.borrow().settings.as_ref().unwrap().playback_volume,
                    Some(50)
                );
                store.invoke_toggle_fullscreen();
            }
            5 if store.get_player_fullscreen() => {
                let overlay = ui.get_video_overlay();
                assert!(overlay.width > 0.);
                let position = LogicalPosition::new(
                    overlay.x + overlay.width - 62.,
                    overlay.y + overlay.height / 2.,
                );
                dispatch(WindowEvent::PointerMoved { position });
            }
            6 => {
                let popup = ui.get_player_volume_overlay();
                assert!(popup.width > 0., "hover didn't reveal fullscreen volume");
                let position = LogicalPosition::new(popup.x + popup.width / 2., popup.y + 72.4);
                dispatch(WindowEvent::PointerMoved { position });
                dispatch(WindowEvent::PointerPressed { position, button });
                dispatch(WindowEvent::PointerReleased { position, button });
                assert_eq!(store.get_playback_volume(), 27);
                let volume = app.borrow().player.as_ref().unwrap().volume_for_test();
                assert!((volume - 0.27).abs() < 0.001);
            }
            7 if app.borrow().pending_settings == 0 => {
                assert_eq!(
                    app.borrow().settings.as_ref().unwrap().playback_volume,
                    Some(27)
                );
                store.invoke_toggle_fullscreen();
                finished.set(true);
                ui.hide().unwrap();
            }
            _ => return,
        }
        phase += 1;
    });
    ui.run()?;
    anyhow::ensure!(
        passed.get(),
        "Playback volume did not survive the hover and drag"
    );
    Ok(())
}
