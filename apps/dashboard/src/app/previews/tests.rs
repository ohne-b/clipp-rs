use super::*;
use crate::platform::ComApartment;
use slint::{LogicalPosition, Timer, platform::WindowEvent};
use std::time::Instant;

// The private-desktop verifier supplies two fixture clips and starts its own recorder.
#[test]
#[ignore = "requires a private Windows desktop and a recorder with two fixture clips"]
fn hover_two_cards_and_leave() -> anyhow::Result<()> {
    anyhow::ensure!(clipp_protocol::scope()?.starts_with("verify-"));
    let _com = ComApartment::init()?;
    let ui = Dashboard::new()?;
    let app = super::super::attach(&ui, None)?;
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
            eprintln!("Hover verification timed out in phase {phase}");
            ui.hide().unwrap();
            return;
        }
        let store = ui.global::<Store>();
        let point = |x| WindowEvent::PointerMoved {
            position: LogicalPosition::new(x, 245.),
        };
        match phase {
            0 if app.borrow().page.clips.len() >= 2 => {
                ui.window().dispatch_event(point(310.));
            }
            1 if store.get_preview_progress() > 0. => {
                first_id = store.get_preview_id();
                first_pixels = store
                    .get_preview_frame()
                    .to_rgba8()
                    .unwrap()
                    .as_bytes()
                    .to_vec();
            }
            2 if store
                .get_preview_frame()
                .to_rgba8()
                .is_some_and(|p| p.as_bytes() != first_pixels) =>
            {
                ui.window().dispatch_event(point(870.));
            }
            3 if store.get_preview_progress() > 0. && store.get_preview_id() != first_id => {
                ui.window().dispatch_event(WindowEvent::PointerExited);
            }
            4 if store.get_preview_id().is_empty() && app.borrow().preview.is_none() => {
                result.set(store.get_preview_frame().size().width == 0);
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
